//! Compara los contadores atómicos con la consulta bajo demanda con la misma carga.
//!
//! Escenario 1: varios hilos registran ventas mientras otro consulta cada `PAUSA_LECTOR`,
//! como un dashboard que se refresca. Un lector sin pausa deja a los escritores sin turno
//! con el `Mutex` de la alternativa 2, y la medición no termina.
//! Escenario 2: cuánto tarda una consulta según cuántas ventas hay guardadas.
//!
//! Se corre con `cargo run --release -p analytics --example benchmark_analytics`.

use analytics::analytics::Analytics;
use analytics::consulta_bajo_demanda::ConsultaBajoDemanda;
use analytics::contadores_atomicos::ContadoresAtomicos;
use analytics::venta::Venta;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Hilos que registran ventas.
const ESCRITORES: usize = 4;
/// Ventas que registra cada hilo en el escenario 1.
const VENTAS_POR_HILO: u64 = 250_000;
/// Repeticiones de cada medición; se queda con la mejor.
const REPETICIONES: usize = 3;
/// Pausa del lector entre una consulta y la siguiente.
const PAUSA_LECTOR: Duration = Duration::from_millis(1);
/// Eventos distintos que reciben ventas.
const EVENTOS: u32 = 8;

/// Una venta cualquiera del evento `n % EVENTOS`.
fn venta(n: u64) -> Venta {
    Venta {
        evento: (n % u64::from(EVENTOS)) as u32,
        entradas: 2,
        monto: 1_000,
    }
}

/// Resultado del escenario 1.
struct Resultado {
    /// Registros por segundo, sumando todos los hilos.
    registros_por_segundo: f64,
    /// Consultas que alcanzó a hacer el lector mientras se vendía.
    consultas: u64,
}

/// Registra con `ESCRITORES` hilos mientras un lector consulta en bucle.
fn escenario_1(analytics: &Arc<dyn Analytics>) -> Resultado {
    let terminado = Arc::new(AtomicBool::new(false));
    let consultas = Arc::new(AtomicU64::new(0));
    let lector = {
        let (analytics, terminado, consultas) = (
            Arc::clone(analytics),
            Arc::clone(&terminado),
            Arc::clone(&consultas),
        );
        thread::spawn(move || {
            while !terminado.load(Ordering::Relaxed) {
                std::hint::black_box(analytics.consultar(1));
                consultas.fetch_add(1, Ordering::Relaxed);
                thread::sleep(PAUSA_LECTOR);
            }
        })
    };
    let inicio = Instant::now();
    let escritores: Vec<_> = (0..ESCRITORES)
        .map(|_| {
            let analytics = Arc::clone(analytics);
            thread::spawn(move || {
                for n in 0..VENTAS_POR_HILO {
                    analytics.registrar(venta(n));
                }
            })
        })
        .collect();
    for escritor in escritores {
        escritor.join().unwrap();
    }
    let tiempo = inicio.elapsed().as_secs_f64();
    terminado.store(true, Ordering::Relaxed);
    lector.join().unwrap();
    Resultado {
        registros_por_segundo: (ESCRITORES as u64 * VENTAS_POR_HILO) as f64 / tiempo,
        consultas: consultas.load(Ordering::Relaxed),
    }
}

/// Tiempo medio de una consulta con `historial` ventas ya registradas.
fn escenario_2(analytics: &dyn Analytics, historial: u64) -> Duration {
    for n in 0..historial {
        analytics.registrar(venta(n));
    }
    let consultas = 20;
    let inicio = Instant::now();
    for _ in 0..consultas {
        std::hint::black_box(analytics.consultar(1));
    }
    inicio.elapsed() / consultas
}

/// Las dos alternativas, creadas de cero cada vez para que no arrastren ventas.
fn alternativas() -> Vec<(&'static str, Arc<dyn Analytics>)> {
    vec![
        (
            "contadores atomicos",
            Arc::new(ContadoresAtomicos::nuevo(0..EVENTOS)),
        ),
        (
            "consulta bajo demanda",
            Arc::new(ConsultaBajoDemanda::nuevo()),
        ),
    ]
}

fn main() {
    println!(
        "Escenario 1: {ESCRITORES} hilos registran {VENTAS_POR_HILO} ventas c/u con un lector consultando cada {PAUSA_LECTOR:?}"
    );
    for indice in 0..2 {
        let mut mejor: Option<Resultado> = None;
        let mut nombre = "";
        for _ in 0..REPETICIONES {
            let (n, analytics) = alternativas().remove(indice);
            nombre = n;
            let r = escenario_1(&analytics);
            if mejor
                .as_ref()
                .is_none_or(|m| r.registros_por_segundo > m.registros_por_segundo)
            {
                mejor = Some(r);
            }
        }
        let r = mejor.unwrap();
        println!(
            "  {nombre:<22} {:>12.0} registros/s   {:>10} consultas hechas",
            r.registros_por_segundo, r.consultas
        );
    }
    println!("Escenario 2: tiempo de una consulta segun las ventas guardadas");
    for historial in [1_000u64, 100_000, 1_000_000] {
        for indice in 0..2 {
            let (nombre, analytics) = alternativas().remove(indice);
            let t = (0..REPETICIONES)
                .map(|_| escenario_2(analytics.as_ref(), historial))
                .min()
                .unwrap();
            println!("  {historial:>9} ventas  {nombre:<22} {t:?}");
        }
    }
}
