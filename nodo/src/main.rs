//! Proceso de un nodo del cluster de ticketing.
//!
//! Lo que decide el nodo está en la máquina de estados de la biblioteca; acá está lo que la
//! conecta con el mundo. El estado tiene un solo dueño, el actor, que corre en el hilo principal
//! y atiende de a un mensaje por vez. Todo lo demás es espera de red y son tareas del runtime:
//! una por conexión de cliente, una por conexión de otro nodo, una que le manda mensajes a cada
//! nodo, el reloj y la que retoma las compras pendientes. Las tareas no comparten el estado: le
//! dejan mensajes al actor en su buzón.

mod actor;
mod cliente_externo;
mod compra_en_curso;
mod correo;
mod direccion_actor;
mod emisor;
mod flujo_compra;
mod reloj;
mod retomador;
mod servidor_clientes;
mod servidor_nodos;

use actor::Actor;
use direccion_actor::DireccionActor;
use flujo_compra::FlujoCompra;
use nodo::archivo_eventos;
use nodo::config::Config;
use nodo::estado_replicado::EstadoReplicado;
use nodo::log_disco::LogDisco;
use nodo::log_nodo::LogNodo;
use nodo::traza;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// Cuántos avisos del reloj hay por período de latido. Con cuatro, un latido o una espera se
/// atrasan como mucho un cuarto de período.
const TICS_POR_LATIDO: u64 = 4;

fn main() {
    if let Err(error) = arrancar() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

/// Lee la configuración, recupera el log del disco y corre el nodo. Solo vuelve si algo falla
/// al arrancar.
fn arrancar() -> Result<(), String> {
    let config = Arc::new(Config::desde_args()?);
    if config.traza {
        traza::activar(config.id);
    }
    let eventos = archivo_eventos::leer(&config.eventos)?;
    let (disco, lineas) = LogDisco::abrir(&config.log, config.fsync)?;
    let log = LogNodo::recuperar(EstadoReplicado::nuevo(eventos), &lineas)
        .map_err(|error| format!("el log {} no se pudo recuperar: {error}", config.log))?;
    println!(
        "[nodo {}] recuperé de {} el log hasta la seq {}, confirmado hasta la {}, en la época {}",
        config.id,
        config.log,
        log.ultima_seq(),
        log.confirmado(),
        log.epoca()
    );
    traza!(
        "arranco: leí mi disco. Tengo anotado hasta la seq {} y apliqué hasta la {}, que es lo confirmado. Estoy en la época {}, sin coordinador",
        log.ultima_seq(),
        log.confirmado(),
        log.epoca()
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| format!("no se pudo crear el runtime: {e}"))?;
    runtime.block_on(correr(config, log, disco))
}

/// Abre los puertos, lanza las tareas y se queda corriendo el actor.
async fn correr(config: Arc<Config>, log: LogNodo, disco: LogDisco) -> Result<(), String> {
    let propio = config.propio();
    let nodos = TcpListener::bind(&propio.nodos)
        .await
        .map_err(|e| format!("no se pudo escuchar nodos en {}: {e}", propio.nodos))?;
    let clientes = TcpListener::bind(&propio.clientes)
        .await
        .map_err(|e| format!("no se pudo escuchar clientes en {}: {e}", propio.clientes))?;
    println!(
        "[nodo {}] escuchando nodos en {} y clientes en {}, con {} pares y {} eventos",
        config.id,
        propio.nodos,
        propio.clientes,
        config.pares().count(),
        log.replicado().eventos().count()
    );

    let (buzon, correo) = mpsc::unbounded_channel();
    let actor = DireccionActor::nueva(buzon);
    let mut emisores = HashMap::new();
    for par in config.pares() {
        let (cola, mensajes) = mpsc::unbounded_channel();
        emisores.insert(par.id, cola);
        tokio::spawn(emisor::correr(
            par.id,
            par.nodos.clone(),
            config.umbral_caida(),
            mensajes,
            actor.clone(),
        ));
    }
    let periodo = Duration::from_millis((config.latido_ms / TICS_POR_LATIDO).max(1));
    tokio::spawn(reloj::correr(periodo, actor.clone()));
    tokio::spawn(servidor_nodos::correr(nodos, actor.clone()));
    let flujo = Arc::new(FlujoCompra::nuevo(&config, actor.clone()));
    tokio::spawn(retomador::correr(
        config.id,
        actor.clone(),
        Arc::clone(&flujo),
    ));
    tokio::spawn(servidor_clientes::correr(clientes, actor, flujo));

    Actor::nuevo(config, log, disco, emisores)
        .correr(correo)
        .await;
    Ok(())
}
