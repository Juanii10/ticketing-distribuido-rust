//! Recepción de los mensajes de los otros nodos. Una tarea acepta las conexiones y hay una
//! tarea por conexión: lee un mensaje por línea, se lo pasa al actor y escribe lo que el actor
//! contesta. Acá no se decide nada.

use crate::direccion_actor::DireccionActor;
use nodo::mensaje_nodo::MensajeNodo;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// Acepta las conexiones de los otros nodos y lanza una tarea por cada una.
pub async fn correr(listener: TcpListener, actor: DireccionActor) {
    loop {
        match listener.accept().await {
            Ok((conexion, _)) => {
                tokio::spawn(atender(conexion, actor.clone()));
            }
            // sin descriptores libres, por ejemplo: se espera un momento y se sigue aceptando
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
}

/// Atiende a un nodo hasta que cierra la conexión. Si manda algo que no se entiende, o el actor
/// no tiene respuesta, se cierra la conexión: para el otro nodo es un mensaje sin contestar.
async fn atender(conexion: TcpStream, actor: DireccionActor) {
    let _ = conexion.set_nodelay(true);
    let (lectura, mut escritura) = conexion.into_split();
    let mut lineas = BufReader::new(lectura).lines();
    while let Ok(Some(linea)) = lineas.next_line().await {
        let Ok(mensaje) = MensajeNodo::parsear(&linea) else {
            break;
        };
        let Some(respuesta) = actor.mensaje(mensaje).await else {
            break;
        };
        if escritura
            .write_all(format!("{respuesta}\n").as_bytes())
            .await
            .is_err()
        {
            break;
        }
    }
}
