//! Generador de carga para el cluster: N clientes concurrentes que le mandan al líder el mismo
//! comando M veces cada uno, siguiendo las redirecciones, y reportan throughput y percentiles de
//! latencia. Sirve para comparar las estrategias de atención de clientes y de sincronización con
//! la misma carga. Para las escrituras que llevan id de pedido, el comando se escribe con `{id}`
//! en ese lugar (`RESERVAR {id} 1 1`) y cada pedido pone el suyo.

mod cliente;
mod config;
mod estadisticas;

use config::Config;
use estadisticas::{ResultadoCliente, percentil};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

fn main() {
    let config = match Config::desde_args() {
        Ok(config) => Arc::new(config),
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };
    let inicio = Instant::now();
    let hilos: Vec<_> = (0..config.clientes)
        .map(|numero| {
            let config = Arc::clone(&config);
            thread::spawn(move || cliente::correr(numero, &config))
        })
        .collect();
    let mut total = ResultadoCliente::nuevo();
    for hilo in hilos {
        if let Ok(resultado) = hilo.join() {
            total.sumar(resultado);
        }
    }
    let duracion = inicio.elapsed();
    let mut latencias = total.latencias_us.clone();
    latencias.sort_unstable();
    let pedidos = latencias.len();
    let segundos = duracion.as_secs_f64().max(f64::EPSILON);
    println!(
        "resultado comando=\"{}\" clientes={} pedidos={} duracion_ms={} pedidos_s={:.0} p50_ms={:.2} p99_ms={:.2} p999_ms={:.2} max_ms={:.2} ok={} err={} fallas={}",
        config.comando,
        config.clientes,
        pedidos,
        duracion.as_millis(),
        pedidos as f64 / segundos,
        percentil(&latencias, 500) as f64 / 1000.0,
        percentil(&latencias, 990) as f64 / 1000.0,
        percentil(&latencias, 999) as f64 / 1000.0,
        latencias.last().copied().unwrap_or(0) as f64 / 1000.0,
        total.ok,
        total.err,
        total.fallas,
    );
}
