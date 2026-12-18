//! El actor del nodo: el único dueño del estado y del log en disco. Recibe de a un mensaje por
//! vez, se lo pasa a la máquina de estados y ejecuta, en orden, las acciones que ella decide.
//!
//! Como nadie más toca el estado, acá no hay candados: las tareas que atienden la red le dejan
//! mensajes en el buzón y esperan la respuesta. El actor es también el único que hace trabajo
//! bloqueante, que es esperar al disco, y por eso corre en el hilo principal del proceso y no
//! en los hilos del runtime, que quedan para la red.

use crate::correo::Correo;
use nodo::accion::Accion;
use nodo::config::Config;
use nodo::estado_nodo::EstadoNodo;
use nodo::evento_nodo::EventoNodo;
use nodo::instante::Instante;
use nodo::linea_log::LineaLog;
use nodo::log_disco::LogDisco;
use nodo::log_nodo::LogNodo;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::respuesta::Respuesta;
use nodo::respuesta_nodo::RespuestaNodo;
use nodo::traza;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot};

/// El actor del nodo.
pub struct Actor {
    /// Id del nodo, para lo que imprime.
    id: u32,
    /// La máquina de estados: el log, el rol y las reglas del protocolo.
    estado: EstadoNodo,
    /// El log en disco.
    disco: LogDisco,
    /// Por dónde sale lo que se le manda a cada uno de los otros nodos.
    emisores: HashMap<u32, mpsc::UnboundedSender<MensajeNodo>>,
    /// Los comandos y pedidos que todavía no se contestaron, por el número con que entraron.
    esperando: HashMap<u64, oneshot::Sender<Respuesta>>,
    /// Número del último comando o pedido que entró.
    ultimo: u64,
    /// Momento en que arrancó el nodo: de acá sale el reloj que solo avanza.
    inicio: Instant,
}

impl Actor {
    /// Arma el actor con el log que el nodo recuperó del disco.
    pub fn nuevo(
        config: Arc<Config>,
        log: LogNodo,
        disco: LogDisco,
        emisores: HashMap<u32, mpsc::UnboundedSender<MensajeNodo>>,
    ) -> Actor {
        let inicio = Instant::now();
        let ahora = Instante {
            ms: 0,
            unix_ms: unix_ms(),
        };
        Actor {
            id: config.id,
            estado: EstadoNodo::nuevo(config, log, ahora),
            disco,
            emisores,
            esperando: HashMap::new(),
            ultimo: 0,
            inicio,
        }
    }

    /// Atiende el buzón hasta que no quede quién le escriba.
    pub async fn correr(mut self, mut buzon: mpsc::UnboundedReceiver<Correo>) {
        while let Some(correo) = buzon.recv().await {
            self.recibir(correo);
        }
    }

    /// El momento actual, medido con el reloj que solo avanza y con la hora del sistema.
    fn ahora(&self) -> Instante {
        Instante {
            ms: u64::try_from(self.inicio.elapsed().as_millis()).unwrap_or(u64::MAX),
            unix_ms: unix_ms(),
        }
    }

    /// Procesa un mensaje del buzón.
    fn recibir(&mut self, correo: Correo) {
        match correo {
            Correo::Tic => self.manejar(EventoNodo::Tic, None),
            Correo::Mensaje { mensaje, responder } => {
                self.manejar(EventoNodo::Mensaje(mensaje), Some(responder))
            }
            Correo::Respuesta {
                de,
                mensaje,
                respuesta,
            } => self.manejar(
                EventoNodo::Respuesta {
                    de,
                    mensaje,
                    respuesta,
                },
                None,
            ),
            Correo::Comando { comando, responder } => {
                let id = self.esperar(responder);
                self.manejar(EventoNodo::Comando { id, comando }, None);
            }
            Correo::Pedido { pedido, responder } => {
                let id = self.esperar(responder);
                self.manejar(EventoNodo::Pedido { id, pedido }, None);
            }
            Correo::Reserva { id, responder } => {
                let _ = responder.send(self.estado.reserva_en_curso(id));
            }
            Correo::PorRetomar { responder } => {
                let _ = responder.send(self.estado.por_retomar(self.ahora()));
            }
        }
    }

    /// Guarda por dónde se contesta un comando o un pedido y devuelve el número con el que la
    /// máquina de estados lo va a nombrar cuando lo conteste.
    fn esperar(&mut self, responder: oneshot::Sender<Respuesta>) -> u64 {
        self.ultimo += 1;
        self.esperando.insert(self.ultimo, responder);
        self.ultimo
    }

    /// Le pasa el evento a la máquina de estados y ejecuta las acciones en el orden en que
    /// vienen. El orden importa: una entrada se anota en disco antes de contestar por ella.
    /// `al_nodo` es por dónde se contesta el mensaje de otro nodo, si el evento es uno.
    fn manejar(&mut self, evento: EventoNodo, mut al_nodo: Option<oneshot::Sender<RespuestaNodo>>) {
        for accion in self.estado.manejar(self.ahora(), evento) {
            match accion {
                Accion::Anotar {
                    lineas,
                    esperar_disco,
                } => self.anotar(&lineas, esperar_disco),
                Accion::Enviar { a, mensaje } => {
                    if let Some(emisor) = self.emisores.get(&a) {
                        let _ = emisor.send(mensaje);
                    }
                }
                Accion::ContestarNodo(respuesta) => {
                    if let Some(responder) = al_nodo.take() {
                        let _ = responder.send(respuesta);
                    }
                }
                Accion::Responder { id, respuesta } => {
                    if let Some(responder) = self.esperando.remove(&id) {
                        // si el cliente cerró la conexión ya no hay a quién contestarle
                        let _ = responder.send(respuesta);
                    }
                }
                Accion::Avisar(texto) => self.avisar(&texto),
                Accion::Detener(motivo) => self.detener(&motivo),
            }
        }
    }

    /// Agrega las líneas al log en disco. Si no se puede escribir, el nodo se detiene: seguir
    /// sería contestar por algo que no quedó guardado.
    fn anotar(&mut self, lineas: &[LineaLog], esperar_disco: bool) {
        if let Err(error) = self.disco.anotar(lineas, esperar_disco) {
            self.detener(&error);
        }
    }

    /// Deja escrito un cambio de rol o de coordinador. Con la traza prendida no hace falta: la
    /// máquina de estados ya lo anotó ahí, con la hora.
    fn avisar(&self, texto: &str) {
        if !traza::activa() {
            println!("[nodo {}] {texto}", self.id);
        }
    }

    /// Termina el proceso. Para los demás nodos es una caída más: eligen otro líder si hacía
    /// falta y siguen.
    fn detener(&self, motivo: &str) -> ! {
        eprintln!("[nodo {}] me detengo: {motivo}", self.id);
        std::process::exit(1);
    }
}

/// Milisegundos desde el inicio de UNIX, según la hora del sistema.
fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}
