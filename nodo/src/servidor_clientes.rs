//! Atención de las conexiones de clientes. Una tarea acepta las conexiones y hay una tarea por
//! conexión: una conexión abierta que no pide nada cuesta una tarea dormida, no un hilo. Cada
//! comando se le pasa al actor y se espera su respuesta; después de un `COMPRAR` la misma tarea
//! lleva la compra contra pagos y mail: la decide, le contesta al cliente y recién después les
//! avisa la decisión a los servicios.

use crate::compra_en_curso::CompraEnCurso;
use crate::direccion_actor::DireccionActor;
use crate::flujo_compra::FlujoCompra;
use nodo::comando::Comando;
use nodo::respuesta::Respuesta;
use nodo::traza;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// Acepta las conexiones de clientes y lanza una tarea por cada una.
pub async fn correr(listener: TcpListener, actor: DireccionActor, flujo: Arc<FlujoCompra>) {
    loop {
        match listener.accept().await {
            Ok((conexion, _)) => {
                tokio::spawn(atender(conexion, actor.clone(), Arc::clone(&flujo)));
            }
            // sin descriptores libres, por ejemplo: se espera un momento y se sigue aceptando
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
}

/// Lee un comando por línea y responde una línea por comando hasta que el cliente cierra.
async fn atender(conexion: TcpStream, actor: DireccionActor, flujo: Arc<FlujoCompra>) {
    let _ = conexion.set_nodelay(true);
    let (lectura, mut escritura) = conexion.into_split();
    let mut lineas = BufReader::new(lectura).lines();
    while let Ok(Some(linea)) = lineas.next_line().await {
        let (respuesta, compra) = procesar(&linea, &actor, &flujo).await;
        let enviada = escritura
            .write_all(format!("{respuesta}\n").as_bytes())
            .await;
        // la compra ya está decidida y contestada. Lo que falta, que pagos cobre y mail envíe,
        // se hace igual aunque el cliente se haya ido. Hasta que termina, la marca le avisa a la
        // revisión de compras a medias que esta compra ya tiene quien la siga
        if let Some(marca) = compra {
            flujo.terminar(marca.reserva()).await;
        }
        if enviada.is_err() {
            break;
        }
    }
}

/// Resuelve un pedido de un cliente y deja en la traza qué llegó y qué se contestó. `PING` no se
/// anota: lo usan las herramientas para averiguar quién es el líder. Si el pedido era una
/// compra, devuelve además la marca de que esta conexión la sigue, para seguirla después de
/// contestar.
async fn procesar(
    linea: &str,
    actor: &DireccionActor,
    flujo: &FlujoCompra,
) -> (Respuesta, Option<CompraEnCurso>) {
    let anotar = linea.trim() != "PING";
    if anotar {
        traza!("llega del cliente: {}", linea.trim());
    }
    let (respuesta, compra) = resolver(linea, actor, flujo).await;
    if anotar {
        traza!("le contesto al cliente: {respuesta}");
    }
    (respuesta, compra)
}

/// Le pasa el comando al actor, que contesta las lecturas con lo confirmado y decide las
/// escrituras, o redirige si este nodo no es el líder. Un `COMPRAR` que quedó anotado sigue acá
/// con la fase 1: al cliente se le contesta cuando la compra está decidida, con la reserva
/// confirmada o con el rechazo. Desde que la compra está anotada, esta conexión la marca como
/// suya.
async fn resolver(
    linea: &str,
    actor: &DireccionActor,
    flujo: &FlujoCompra,
) -> (Respuesta, Option<CompraEnCurso>) {
    let Ok(comando) = Comando::parsear(linea) else {
        return (Respuesta::ComandoInvalido, None);
    };
    let es_compra = matches!(comando, Comando::Comprar { .. });
    match actor.comando(comando).await {
        Respuesta::Reserva { id, .. } if es_compra => {
            let marca = flujo.seguir(id);
            (flujo.decidir(id).await, Some(marca))
        }
        respuesta => (respuesta, None),
    }
}
