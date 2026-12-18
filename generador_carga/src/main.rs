//! Generador de carga: valida entradas en paralelo y reporta throughput y latencias.

mod carga;
mod config;
mod estadisticas;

use config::Config;
use estadisticas::{ResultadoHilo, percentil};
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
    let hilos: Vec<_> = (0..config.hilos)
        .map(|indice| {
            let config = Arc::clone(&config);
            thread::spawn(move || carga::ejecutar_hilo(&config, indice))
        })
        .collect();
    let mut total = ResultadoHilo::nuevo();
    let mut errores = 0;
    for hilo in hilos {
        match hilo.join() {
            Ok(Ok(resultado)) => {
                total.latencias_us.extend(resultado.latencias_us);
                total.aceptadas += resultado.aceptadas;
                total.ya_usadas += resultado.ya_usadas;
                total.inexistentes += resultado.inexistentes;
                total.otras += resultado.otras;
            }
            Ok(Err(error)) => {
                eprintln!("hilo con error: {error}");
                errores += 1;
            }
            Err(_) => errores += 1,
        }
    }
    let segundos = inicio.elapsed().as_secs_f64();
    total.latencias_us.sort_unstable();
    let validaciones = total.latencias_us.len();
    let repetidas = total.aceptadas.saturating_sub(config.entradas);
    println!(
        "hilos={} entradas={} rondas={}",
        config.hilos, config.entradas, config.rondas
    );
    println!("validaciones={validaciones} duracion_s={segundos:.3}");
    println!(
        "validaciones_por_segundo={:.0}",
        validaciones as f64 / segundos
    );
    println!(
        "latencia_us p50={} p99={} p999={}",
        percentil(&total.latencias_us, 500),
        percentil(&total.latencias_us, 990),
        percentil(&total.latencias_us, 999)
    );
    println!(
        "aceptadas={} ya_usadas={} inexistentes={} otras={} hilos_con_error={errores}",
        total.aceptadas, total.ya_usadas, total.inexistentes, total.otras
    );
    println!("entradas_aceptadas_mas_de_una_vez={repetidas}");
    if repetidas > 0 || errores > 0 || total.otras > 0 {
        std::process::exit(2);
    }
}
