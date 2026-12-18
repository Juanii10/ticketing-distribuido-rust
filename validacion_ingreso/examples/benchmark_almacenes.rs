//! Compara las tres estrategias de validación con la misma carga, sin red de por medio.
//!
//! Cada hilo recorre todas las entradas varias veces, igual que el generador de carga, así que
//! todos pelean por las mismas entradas. Se corre con
//! `cargo run --release -p validacion_ingreso --example benchmark_almacenes`.

use std::sync::Arc;
use std::thread;
use std::time::Instant;
use validacion_ingreso::almacen_actores::AlmacenActores;
use validacion_ingreso::almacen_entradas::AlmacenEntradas;
use validacion_ingreso::almacen_global::AlmacenGlobal;
use validacion_ingreso::almacen_particionado::AlmacenParticionado;
use validacion_ingreso::resultado_validacion::ResultadoValidacion;

/// Entradas válidas (`e0` a `e999`).
const ENTRADAS: usize = 1_000;
/// Cuántas veces recorre cada hilo todas las entradas.
const RONDAS: usize = 20;
/// Particiones del mapa particionado y puertas del actor.
const PARTICIONES: usize = 16;
/// Repeticiones de cada medición; se queda con la mejor.
const REPETICIONES: usize = 3;

/// Los ids `e0`, `e1`, ... de las entradas válidas.
fn ids() -> Vec<String> {
    (0..ENTRADAS).map(|i| format!("e{i}")).collect()
}

/// Una estrategia nueva, con todas las entradas sin usar.
fn crear(nombre: &str) -> Arc<dyn AlmacenEntradas> {
    match nombre {
        "lock global" => Arc::new(AlmacenGlobal::nuevo(ids())),
        "mapa particionado" => Arc::new(AlmacenParticionado::nuevo(ids(), PARTICIONES)),
        _ => Arc::new(AlmacenActores::nuevo(ids(), PARTICIONES)),
    }
}

/// Corre `hilos` hilos validando todo y devuelve validaciones por segundo y entradas aceptadas.
fn medir(almacen: &Arc<dyn AlmacenEntradas>, hilos: usize, ids: &Arc<Vec<String>>) -> (f64, usize) {
    let inicio = Instant::now();
    let trabajadores: Vec<_> = (0..hilos)
        .map(|_| {
            let (almacen, ids) = (Arc::clone(almacen), Arc::clone(ids));
            thread::spawn(move || {
                let mut aceptadas = 0;
                for _ in 0..RONDAS {
                    for id in ids.iter() {
                        if almacen.validar(id) == ResultadoValidacion::Aceptada {
                            aceptadas += 1;
                        }
                    }
                }
                aceptadas
            })
        })
        .collect();
    let aceptadas = trabajadores.into_iter().map(|t| t.join().unwrap()).sum();
    let validaciones = (hilos * RONDAS * ENTRADAS) as f64;
    (validaciones / inicio.elapsed().as_secs_f64(), aceptadas)
}

fn main() {
    let ids = Arc::new(ids());
    println!("{ENTRADAS} entradas, {RONDAS} rondas por hilo, {PARTICIONES} particiones o puertas");
    println!(
        "{:<8}{:<20}{:>18}{:>12}",
        "hilos", "estrategia", "validaciones/s", "aceptadas"
    );
    for hilos in [1, 8, 32] {
        for nombre in ["lock global", "mapa particionado", "actor por puerta"] {
            let mejor = (0..REPETICIONES)
                .map(|_| medir(&crear(nombre), hilos, &ids))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap();
            println!("{hilos:<8}{nombre:<20}{:>18.0}{:>12}", mejor.0, mejor.1);
        }
    }
}
