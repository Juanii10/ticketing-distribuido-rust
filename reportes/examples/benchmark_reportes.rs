//! Mide cuánto frena un reporte batch a las compras mientras corre.
//!
//! Cuatro hilos compran sobre un nodo que ya tiene historial y se anota la latencia de cada
//! operación (esperar el candado más aplicarla). Mientras tanto se corre cada alternativa de
//! reporte en bucle. Antes hay que compilar el proceso de reporte:
//!
//! ```text
//! cargo build --release -p reportes
//! cargo run --release -p reportes --example benchmark_reportes
//! ```

use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::estado_replicado::EstadoReplicado;
use nodo::log_nodo::LogNodo;
use nodo::operacion::Operacion;
use reportes::reporte_en_hilo;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Ventas confirmadas que el nodo ya tiene antes de empezar a medir.
const HISTORIAL: u64 = 100_000;
/// Hilos que compran.
const COMPRADORES: usize = 4;
/// Compras que hace cada hilo mientras se mide.
const COMPRAS_POR_HILO: u64 = 10_000;
/// Asientos por fila de la única zona del evento.
const ASIENTOS_POR_FILA: u64 = 1_000;
/// Entradas por lote en la variante del hilo que copia de a poco.
const LOTE_CHICO: usize = 5_000;

/// Cómo se genera el reporte mientras se compra.
#[derive(Clone)]
enum Alternativa {
    /// Nadie genera reportes: la línea de base.
    Ninguno,
    /// Un hilo del nodo, copiando de a `lote` entradas bajo el candado.
    Hilo(usize),
    /// Un proceso aparte que lee el archivo de log.
    Proceso(String),
}

/// Lo que se midió en un escenario.
struct Resultado {
    /// Latencias de cada operación de compra, en nanosegundos, ordenadas.
    latencias: Vec<u64>,
    /// Reportes completos que se alcanzaron a generar.
    reportes: u64,
    /// Duración media de un reporte.
    duracion_reporte: Duration,
    /// Tiempo que tardaron los compradores en terminar.
    duracion_compras: Duration,
}

/// Un nodo con `HISTORIAL` ventas confirmadas.
fn nodo_con_historial() -> LogNodo {
    let filas = 500;
    let evento = Evento::nuevo(
        1,
        "estadio",
        vec![Zona::nueva(filas, ASIENTOS_POR_FILA as u16)],
    );
    let mut estado = LogNodo::nuevo(EstadoReplicado::nuevo(vec![evento]));
    for venta in 0..HISTORIAL {
        for paso in 0..4 {
            let seq = estado.ultima_seq() + 1;
            let operacion = paso_de_compra(paso, seq, seq - u64::from(paso), venta * 2);
            estado.agregar(1, operacion);
            estado.confirmar_hasta(seq).unwrap();
        }
    }
    estado
}

/// El asiento número `indice` de la zona.
fn asiento(indice: u64) -> AsientoId {
    AsientoId::nuevo(
        0,
        (indice / ASIENTOS_POR_FILA) as u16,
        (indice % ASIENTOS_POR_FILA) as u16,
    )
}

/// El paso `paso` (0 a 3) de una compra de dos asientos desde `primer_asiento`. `reserva` es el
/// id de la reserva, que es la secuencia de su primer paso.
fn paso_de_compra(paso: u8, seq: u64, reserva: u64, primer_asiento: u64) -> Operacion {
    match paso {
        0 => Operacion::Reservar {
            id_pedido: format!("p-{seq}"),
            evento: 1,
            reserva: seq,
            duracion_ms: 300_000,
            asientos: vec![asiento(primer_asiento), asiento(primer_asiento + 1)],
        },
        1 => Operacion::Preparar {
            reserva,
            operacion_id: format!("op-{reserva}"),
            email: "a@b.c".to_string(),
            monto: 1_500,
            en_ms: 0,
        },
        2 => Operacion::Confirmar { reserva, en_ms: 0 },
        _ => Operacion::Terminar { reserva },
    }
}

/// Hace una compra completa y anota la latencia de cada uno de sus cuatro pasos.
fn comprar(estado: &Mutex<LogNodo>, siguiente: &AtomicU64, latencias: &mut Vec<u64>) {
    let primer_asiento = siguiente.fetch_add(2, Ordering::Relaxed);
    let mut reserva = 0;
    for paso in 0..4 {
        let inicio = Instant::now();
        let mut estado = estado.lock().unwrap();
        let seq = estado.ultima_seq() + 1;
        if paso == 0 {
            reserva = seq;
        }
        let operacion = paso_de_compra(paso, seq, reserva, primer_asiento);
        estado.agregar(1, operacion);
        estado.confirmar_hasta(seq).unwrap();
        drop(estado);
        latencias.push(inicio.elapsed().as_nanos() as u64);
    }
}

/// Genera reportes en bucle hasta que `terminado` se prenda; devuelve cuántos y cuánto tardó
/// cada uno en promedio.
fn reportar(
    alternativa: &Alternativa,
    estado: &Mutex<LogNodo>,
    terminado: &AtomicBool,
) -> (u64, Duration) {
    let (mut cantidad, mut total) = (0u64, Duration::ZERO);
    while !terminado.load(Ordering::Relaxed) {
        let inicio = Instant::now();
        match alternativa {
            Alternativa::Ninguno => return (0, Duration::ZERO),
            Alternativa::Hilo(lote) => {
                std::hint::black_box(reporte_en_hilo::generar(estado, *lote));
            }
            Alternativa::Proceso(ruta) => {
                let salida = Command::new(proceso_de_reporte())
                    .arg(ruta)
                    .output()
                    .expect("no se pudo lanzar reporte_log");
                assert!(salida.status.success(), "reporte_log falló");
            }
        }
        total += inicio.elapsed();
        cantidad += 1;
    }
    (cantidad, total / cantidad.max(1) as u32)
}

/// Ruta del ejecutable `reporte_log`, que está dos carpetas más arriba que este ejemplo.
fn proceso_de_reporte() -> std::path::PathBuf {
    let ejemplo = std::env::current_exe().unwrap();
    let carpeta = ejemplo.parent().and_then(|p| p.parent()).unwrap();
    carpeta.join(format!("reporte_log{}", std::env::consts::EXE_SUFFIX))
}

/// Corre un escenario completo con un nodo nuevo.
fn escenario(alternativa: &Alternativa) -> Resultado {
    let estado = Arc::new(Mutex::new(nodo_con_historial()));
    let siguiente = Arc::new(AtomicU64::new(HISTORIAL * 2));
    let terminado = Arc::new(AtomicBool::new(false));
    let reportero = {
        let (alternativa, estado, terminado) = (
            alternativa.clone(),
            Arc::clone(&estado),
            Arc::clone(&terminado),
        );
        thread::spawn(move || reportar(&alternativa, &estado, &terminado))
    };
    thread::sleep(Duration::from_millis(50));
    let inicio = Instant::now();
    let compradores: Vec<_> = (0..COMPRADORES)
        .map(|_| {
            let (estado, siguiente) = (Arc::clone(&estado), Arc::clone(&siguiente));
            thread::spawn(move || {
                let mut latencias = Vec::new();
                for _ in 0..COMPRAS_POR_HILO {
                    comprar(&estado, &siguiente, &mut latencias);
                }
                latencias
            })
        })
        .collect();
    let mut latencias: Vec<u64> = compradores
        .into_iter()
        .flat_map(|hilo| hilo.join().unwrap())
        .collect();
    let duracion_compras = inicio.elapsed();
    terminado.store(true, Ordering::Relaxed);
    let (reportes, duracion_reporte) = reportero.join().unwrap();
    latencias.sort_unstable();
    Resultado {
        latencias,
        reportes,
        duracion_reporte,
        duracion_compras,
    }
}

/// El valor en el percentil `p` (de 0 a 100) de una lista ordenada.
fn percentil(ordenada: &[u64], p: f64) -> u64 {
    let indice = ((ordenada.len() as f64 - 1.0) * p / 100.0).round() as usize;
    ordenada[indice]
}

fn main() {
    let ruta = std::env::temp_dir().join(format!("benchmark-reportes-{}.log", std::process::id()));
    let ruta = ruta.to_string_lossy().into_owned();
    let estado = nodo_con_historial();
    let mut texto: String = estado
        .desde(1, usize::MAX)
        .iter()
        .map(|entrada| format!("{} 1 {}\n", entrada.seq, entrada.operacion))
        .collect();
    texto.push_str(&format!("COMMIT {}\n", estado.confirmado()));
    fs::write(&ruta, texto).unwrap();
    drop(estado);
    println!(
        "{COMPRADORES} hilos hacen {COMPRAS_POR_HILO} compras c/u (4 operaciones) sobre un nodo con {HISTORIAL} ventas"
    );
    let mut alternativas = vec![
        ("sin reporte", Alternativa::Ninguno),
        ("hilo, todo de una vez", Alternativa::Hilo(usize::MAX)),
        ("hilo, por lotes", Alternativa::Hilo(LOTE_CHICO)),
    ];
    if proceso_de_reporte().exists() {
        alternativas.push(("proceso aparte", Alternativa::Proceso(ruta.clone())));
    } else {
        println!(
            "(falta {}: correr antes `cargo build --release -p reportes`)",
            proceso_de_reporte().display()
        );
    }
    println!(
        "{:<24}{:>9}{:>9}{:>10}{:>11}{:>10}{:>14}{:>11}",
        "alternativa",
        "p50 us",
        "p99 us",
        "p99.9 us",
        "max us",
        "reportes",
        "ms/reporte",
        "compras ms"
    );
    for (nombre, alternativa) in &alternativas {
        let mejor = (0..2)
            .map(|_| escenario(alternativa))
            .min_by_key(|r| percentil(&r.latencias, 99.9))
            .unwrap();
        let l = &mejor.latencias;
        let us = |ns: u64| ns as f64 / 1_000.0;
        println!(
            "{nombre:<24}{:>9.2}{:>9.2}{:>10.1}{:>11.0}{:>10}{:>14.0}{:>11.0}",
            us(percentil(l, 50.0)),
            us(percentil(l, 99.0)),
            us(percentil(l, 99.9)),
            us(l[l.len() - 1]),
            mejor.reportes,
            mejor.duracion_reporte.as_secs_f64() * 1_000.0,
            mejor.duracion_compras.as_secs_f64() * 1_000.0,
        );
    }
    fs::remove_file(&ruta).ok();
}
