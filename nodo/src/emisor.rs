//! Envío de mensajes a otro nodo. Hay una tarea de estas por cada uno de los demás nodos del
//! cluster: toma de su cola lo que el actor quiere mandarle, lo manda, espera la respuesta y se
//! la deja al actor en el buzón. Es todo espera de red, así que es una tarea y no un hilo.
//!
//! Por cada mensaje que sale de la cola le vuelve al actor exactamente un aviso: la respuesta,
//! o que no hubo. Así el actor siempre sabe si tiene algo pendiente con ese nodo.
//!
//! Con la traza prendida anota cada mensaje y su respuesta tal como viajan.

use crate::direccion_actor::DireccionActor;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::respuesta_nodo::RespuestaNodo;
use nodo::traza;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

/// Manda al nodo `id`, que escucha en `direccion`, los mensajes que van llegando a `cola`, de a
/// uno, y le avisa al actor cómo salió cada uno. `espera` es cuánto se espera una respuesta
/// antes de dar el mensaje por perdido.
pub async fn correr(
    id: u32,
    direccion: String,
    espera: Duration,
    mut cola: mpsc::UnboundedReceiver<MensajeNodo>,
    actor: DireccionActor,
) {
    // la conexión se reusa entre mensajes: abrir una por latido no tiene sentido
    let mut conexion = None;
    let mut confirmado_mostrado = None;
    while let Some(mensaje) = cola.recv().await {
        let nombre = nombre_en_traza(&mensaje, &mut confirmado_mostrado);
        match nombre {
            Some("latido") => traza!("le mando al nodo {id} un latido: {mensaje}"),
            Some(_) => traza!("le mando al nodo {id}: {mensaje}"),
            None => {}
        }
        let linea = format!("{mensaje}\n");
        let respuesta = timeout(espera, entregar(&mut conexion, &direccion, &linea))
            .await
            .ok()
            .flatten();
        if let Some(nombre) = nombre {
            match &respuesta {
                Some(respuesta) => traza!("el nodo {id} contestó el {nombre}: {respuesta}"),
                None => traza!("el nodo {id} no contestó el {nombre}"),
            }
        }
        actor.respuesta(id, mensaje, respuesta);
    }
}

/// Cómo nombra la traza al mensaje, o `None` si no lo muestra. Los latidos, que son los
/// `REPLICAR` sin entradas, salen a cada rato y taparían todo lo demás: muestra solo los que le
/// llevan a este nodo un confirmado que la traza todavía no le mostró, porque esos son el aviso
/// de commit. `confirmado_mostrado` es el último que le mostró.
fn nombre_en_traza(
    mensaje: &MensajeNodo,
    confirmado_mostrado: &mut Option<u64>,
) -> Option<&'static str> {
    match mensaje {
        MensajeNodo::Replicar {
            confirmado,
            entradas,
            ..
        } => {
            let latido = entradas.is_empty();
            if latido && *confirmado_mostrado == Some(*confirmado) {
                return None;
            }
            *confirmado_mostrado = Some(*confirmado);
            Some(if latido { "latido" } else { "REPLICAR" })
        }
        MensajeNodo::Election { .. } => Some("ELECTION"),
        MensajeNodo::Coordinator { .. } => Some("COORDINATOR"),
    }
}

/// Manda la línea y devuelve la respuesta, o `None` si el nodo no contestó. Si la conexión que
/// ya estaba abierta falla, puede ser que el otro nodo se haya reiniciado: prueba una vez más
/// con una nueva. Repetir un mensaje no cambia nada, porque todos se pueden recibir dos veces.
///
/// Si quien llama corta la espera a la mitad, `conexion` queda vacía: una respuesta que llegue
/// tarde no se puede confundir con la del mensaje siguiente.
async fn entregar(
    conexion: &mut Option<BufReader<TcpStream>>,
    direccion: &str,
    linea: &str,
) -> Option<RespuestaNodo> {
    if let Some(mut abierta) = conexion.take()
        && let Some(respuesta) = intercambiar(&mut abierta, linea).await
    {
        *conexion = Some(abierta);
        return Some(respuesta);
    }
    let stream = TcpStream::connect(direccion).await.ok()?;
    let _ = stream.set_nodelay(true);
    let mut nueva = BufReader::new(stream);
    let respuesta = intercambiar(&mut nueva, linea).await?;
    *conexion = Some(nueva);
    Some(respuesta)
}

/// Escribe la línea en la conexión y lee la línea de respuesta.
async fn intercambiar(conexion: &mut BufReader<TcpStream>, linea: &str) -> Option<RespuestaNodo> {
    conexion.get_mut().write_all(linea.as_bytes()).await.ok()?;
    let mut respuesta = String::new();
    let leidos = conexion.read_line(&mut respuesta).await.ok()?;
    if leidos == 0 {
        return None;
    }
    RespuestaNodo::parsear(respuesta.trim()).ok()
}
