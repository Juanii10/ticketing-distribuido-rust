//! Atención de conexiones TCP del servidor de validación de ingreso. Una tarea acepta las
//! conexiones y hay una tarea por conexión: un molinete conectado que no manda nada cuesta una
//! tarea dormida, no un hilo.

use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use validacion_ingreso::almacen_entradas::AlmacenEntradas;

/// Acepta las conexiones de los molinetes y lanza una tarea por cada una.
pub async fn correr<A: AlmacenEntradas + 'static>(listener: TcpListener, almacen: A) {
    let almacen = Arc::new(almacen);
    loop {
        match listener.accept().await {
            Ok((conexion, _)) => {
                tokio::spawn(atender_cliente(conexion, Arc::clone(&almacen)));
            }
            // sin descriptores libres, por ejemplo: se espera un momento y se sigue aceptando
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
}

/// Atiende una conexión: lee un comando por línea y responde una línea por comando.
async fn atender_cliente<A: AlmacenEntradas>(conexion: TcpStream, almacen: Arc<A>) {
    let _ = conexion.set_nodelay(true);
    let (lectura, mut escritura) = conexion.into_split();
    let mut lineas = BufReader::new(lectura).lines();
    while let Ok(Some(linea)) = lineas.next_line().await {
        let respuesta = procesar_linea(&linea, almacen.as_ref()).await;
        if escritura
            .write_all(format!("{respuesta}\n").as_bytes())
            .await
            .is_err()
        {
            break;
        }
    }
}

/// Interpreta una línea del protocolo y devuelve la respuesta a enviar al molinete.
async fn procesar_linea<A: AlmacenEntradas>(linea: &str, almacen: &A) -> String {
    let partes: Vec<&str> = linea.split_whitespace().collect();
    match partes.as_slice() {
        ["VALIDAR", entrada_id] => almacen
            .validar_desde_tarea(entrada_id)
            .await
            .como_respuesta()
            .to_string(),
        _ => "ERR COMANDO_INVALIDO".to_string(),
    }
}
