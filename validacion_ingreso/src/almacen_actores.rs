//! Estrategia de actores: un hilo por puerta que es el único dueño de sus entradas.

use crate::almacen_entradas::AlmacenEntradas;
use crate::pedido_validacion::PedidoValidacion;
use crate::resultado_validacion::ResultadoValidacion;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use tokio::sync::oneshot;

/// Almacén con un actor por puerta. Cada actor es un hilo que tiene su propio mapa de entradas
/// y atiende los pedidos de su buzón de a uno, en orden de llegada. Como nadie más toca ese
/// mapa, no hace falta ningún `Mutex`: la exclusión mutua sale de que un solo hilo lo usa.
///
/// Los actores son hilos y no tareas de Tokio porque lo que hacen es trabajo de CPU: buscar la
/// entrada en su mapa y marcarla, sin red ni disco de por medio. La espera de la red queda del
/// lado del servidor, en sus tareas, que le dejan el pedido al actor y esperan la respuesta con
/// `.await` sin ocupar un hilo del runtime.
pub struct AlmacenActores {
    /// Buzón de cada puerta; cada entrada va siempre al buzón de la misma puerta.
    buzones: Vec<Sender<PedidoValidacion>>,
    /// Hilos de los actores, para esperarlos cuando el almacén se cierra.
    hilos: Vec<JoinHandle<()>>,
}

impl AlmacenActores {
    /// Crea el almacén con `puertas` actores (al menos 1) y las entradas dadas, todas sin usar.
    /// El protocolo no dice por qué puerta entra cada entrada, así que se reparten por hash del
    /// id, igual que en `AlmacenParticionado`: las dos estrategias dividen el trabajo de la
    /// misma manera y difieren solo en cómo protegen cada parte.
    pub fn nuevo(ids: impl IntoIterator<Item = String>, puertas: usize) -> Self {
        let puertas = puertas.max(1);
        let mut mapas: Vec<HashMap<String, bool>> = (0..puertas).map(|_| HashMap::new()).collect();
        for id in ids {
            let indice = Self::indice(&id, puertas);
            mapas[indice].insert(id, false);
        }
        let mut buzones = Vec::with_capacity(puertas);
        let mut hilos = Vec::with_capacity(puertas);
        for mapa in mapas {
            let (emisor, receptor) = mpsc::channel();
            buzones.push(emisor);
            hilos.push(thread::spawn(move || atender(mapa, receptor)));
        }
        AlmacenActores { buzones, hilos }
    }

    /// Calcula la puerta que le corresponde a `entrada_id`.
    fn indice(entrada_id: &str, cantidad: usize) -> usize {
        let mut hasher = DefaultHasher::new();
        entrada_id.hash(&mut hasher);
        (hasher.finish() as usize) % cantidad
    }

    /// Le deja el pedido al actor de la puerta de la entrada y devuelve el canal por el que va a
    /// llegar la respuesta.
    fn pedir(&self, entrada_id: &str) -> oneshot::Receiver<ResultadoValidacion> {
        let indice = Self::indice(entrada_id, self.buzones.len());
        let (responder, esperar) = oneshot::channel();
        let pedido = PedidoValidacion {
            entrada_id: entrada_id.to_string(),
            respuesta: responder,
        };
        self.buzones[indice]
            .send(pedido)
            .expect("el actor de la puerta terminó antes de tiempo");
        esperar
    }
}

/// Bucle de un actor: atiende pedidos hasta que se cierran todos los emisores de su buzón.
fn atender(mut entradas: HashMap<String, bool>, buzon: Receiver<PedidoValidacion>) {
    while let Ok(pedido) = buzon.recv() {
        let resultado = match entradas.get_mut(&pedido.entrada_id) {
            None => ResultadoValidacion::Inexistente,
            Some(usada) if *usada => ResultadoValidacion::YaUsada,
            Some(usada) => {
                *usada = true;
                ResultadoValidacion::Aceptada
            }
        };
        let _ = pedido.respuesta.send(resultado);
    }
}

impl AlmacenEntradas for AlmacenActores {
    /// Manda el pedido al actor de la puerta y bloquea el hilo hasta su respuesta. Como un solo
    /// actor decide sobre cada entrada y lo hace de a un pedido por vez, solo el primero la
    /// acepta. Desde una tarea de Tokio no se puede usar: entra en pánico en vez de bloquear.
    fn validar(&self, entrada_id: &str) -> ResultadoValidacion {
        self.pedir(entrada_id)
            .blocking_recv()
            .expect("el actor de la puerta no respondió el pedido")
    }

    /// Manda el pedido y la tarea se duerme hasta que el actor contesta, sin trabar el hilo del
    /// runtime mientras tanto.
    async fn validar_desde_tarea(&self, entrada_id: &str) -> ResultadoValidacion {
        self.pedir(entrada_id)
            .await
            .expect("el actor de la puerta no respondió el pedido")
    }
}

impl Drop for AlmacenActores {
    /// Cierra los buzones, con lo que cada actor termina su bucle, y espera a que terminen.
    fn drop(&mut self) {
        self.buzones.clear();
        for hilo in self.hilos.drain(..) {
            let _ = hilo.join();
        }
    }
}
