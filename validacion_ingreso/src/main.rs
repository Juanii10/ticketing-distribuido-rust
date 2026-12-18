//! Servidor de validación de ingreso. Responde `VALIDAR entrada_id` por TCP.
//!
//! La red corre sobre Tokio, con una tarea por molinete conectado, porque lo que hace cada
//! conexión es esperar la próxima línea. Las validaciones las decide el almacén de la estrategia
//! elegida.

mod config;
mod estrategia;
mod servidor;

use config::Config;
use estrategia::Estrategia;
use tokio::net::TcpListener;
use validacion_ingreso::almacen_actores::AlmacenActores;
use validacion_ingreso::almacen_global::AlmacenGlobal;
use validacion_ingreso::almacen_particionado::AlmacenParticionado;

fn main() {
    let config = match Config::desde_args() {
        Ok(config) => config,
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
    runtime.block_on(servir(config));
}

/// Abre el puerto y atiende a los molinetes con el almacén de la estrategia elegida.
async fn servir(config: Config) {
    let listener = match TcpListener::bind(("0.0.0.0", config.puerto)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("no se pudo abrir el puerto {}: {error}", config.puerto);
            std::process::exit(1);
        }
    };
    println!(
        "[validacion_ingreso] escuchando en el puerto {} con {} entradas",
        config.puerto, config.entradas
    );
    let ids = (0..config.entradas).map(|i| format!("e{i}"));
    match config.estrategia {
        Estrategia::Global => servidor::correr(listener, AlmacenGlobal::nuevo(ids)).await,
        Estrategia::Particionado => {
            servidor::correr(
                listener,
                AlmacenParticionado::nuevo(ids, config.particiones),
            )
            .await
        }
        Estrategia::Actores => {
            servidor::correr(listener, AlmacenActores::nuevo(ids, config.particiones)).await
        }
    }
}
