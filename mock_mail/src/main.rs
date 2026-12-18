//! Mock del servicio de mail. Es un participante del commit en dos fases de la compra: contesta
//! `PREPARE operacion_id email entradas`, `COMMIT operacion_id` y `ABORT operacion_id` por TCP, y
//! anota cada operación en un log en disco que relee al arrancar.
//!
//! La red corre sobre Tokio, con una tarea por conexión. El estado del participante es uno solo
//! y está detrás de un candado de Tokio.

mod config;
mod servidor;

use common::participante::Participante;
use common::prng::Prng;
use config::Config;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

fn main() {
    let config = match Config::desde_args() {
        Ok(config) => Arc::new(config),
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };
    let participante = match Participante::abrir(&config.log) {
        Ok(participante) => Arc::new(Mutex::new(participante)),
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("no se pudo crear el runtime: {error}");
            std::process::exit(1);
        }
    };
    runtime.block_on(servir(config, participante));
}

/// Abre el puerto y atiende las conexiones.
async fn servir(config: Arc<Config>, participante: Arc<Mutex<Participante>>) {
    let listener = match TcpListener::bind(("0.0.0.0", config.puerto)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("no se pudo abrir el puerto {}: {error}", config.puerto);
            std::process::exit(1);
        }
    };
    println!(
        "[mock_mail] escuchando en el puerto {}, con el log en {}",
        config.puerto, config.log
    );
    let prng = Arc::new(Prng::nuevo());
    servidor::correr(listener, config, participante, prng).await;
}
