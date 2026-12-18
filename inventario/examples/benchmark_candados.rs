//! Compara el inventario de un solo candado con el de un candado por zona.
//!
//! Se corre con `cargo run --release -p inventario --example benchmark_candados`.
use inventario::almacen_inventario::AlmacenInventario;
use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::inventario_global::InventarioGlobal;
use inventario::inventario_por_zona::InventarioPorZona;
use inventario::reserva_id::ReservaId;
use inventario::zona::Zona;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

/// Cantidad de zonas del estadio de prueba.
const ZONAS: u16 = 8;
/// Filas de cada zona.
const FILAS: u16 = 50;
/// Asientos de cada fila.
const ASIENTOS_POR_FILA: u16 = 50;
/// Asientos que pide cada reserva.
const ASIENTOS_POR_RESERVA: u16 = 4;
/// Cantidades de hilos a probar.
const HILOS: [u16; 4] = [1, 2, 4, 8];
/// Cada medición se repite y se queda con la mejor, para descartar ruido del sistema.
const REPETICIONES: usize = 3;

/// Las zonas del estadio de prueba.
fn zonas() -> Vec<Zona> {
    (0..ZONAS)
        .map(|_| Zona::nueva(FILAS, ASIENTOS_POR_FILA))
        .collect()
}

/// Inventario con un solo candado para todo el evento.
fn inventario_global() -> Arc<dyn AlmacenInventario> {
    Arc::new(InventarioGlobal::nuevo(Evento::nuevo(1, "Final", zonas())))
}

/// Inventario con un candado por zona.
fn inventario_por_zona() -> Arc<dyn AlmacenInventario> {
    Arc::new(InventarioPorZona::nuevo(zonas()))
}

/// Qué hace cada hilo en una medición.
#[derive(Clone, Copy)]
struct Prueba {
    /// Zona en la que trabaja cada hilo (cada hilo usa además su propia fila).
    zona_de: fn(u16) -> u16,
    /// Cuántas veces repite cada hilo su ciclo de trabajo.
    vueltas: u64,
    /// Si en cada vuelta, además de reservar y liberar, cuenta los asientos libres.
    consultar: bool,
}

impl Prueba {
    /// Operaciones que hace un hilo en cada vuelta.
    fn operaciones_por_vuelta(&self) -> u64 {
        if self.consultar { 3 } else { 2 }
    }
}

/// Cuánto tardan `hilos` hilos en completar la prueba.
fn medir(inventario: &Arc<dyn AlmacenInventario>, hilos: u16, prueba: Prueba) -> Duration {
    let largada = Arc::new(Barrier::new(hilos as usize + 1));
    let trabajadores: Vec<_> = (0..hilos)
        .map(|hilo| {
            let inventario = Arc::clone(inventario);
            let largada = Arc::clone(&largada);
            thread::spawn(move || {
                let zona = (prueba.zona_de)(hilo);
                let asientos: Vec<AsientoId> = (0..ASIENTOS_POR_RESERVA)
                    .map(|n| AsientoId::nuevo(zona, hilo, n))
                    .collect();
                largada.wait();
                for vuelta in 0..prueba.vueltas {
                    let reserva = ReservaId(hilo as u64 * prueba.vueltas + vuelta);
                    inventario.reservar(reserva, &asientos).unwrap();
                    inventario.liberar(reserva).unwrap();
                    if prueba.consultar {
                        inventario.libres();
                    }
                }
            })
        })
        .collect();
    largada.wait();
    let inicio = Instant::now();
    for trabajador in trabajadores {
        trabajador.join().unwrap();
    }
    inicio.elapsed()
}

/// Operaciones por segundo de la mejor de varias mediciones, con un inventario nuevo cada vez.
fn rendimiento(crear: fn() -> Arc<dyn AlmacenInventario>, hilos: u16, prueba: Prueba) -> f64 {
    let mejor = (0..REPETICIONES)
        .map(|_| medir(&crear(), hilos, prueba))
        .min()
        .expect("hay al menos una repetición");
    let operaciones = hilos as u64 * prueba.vueltas * prueba.operaciones_por_vuelta();
    operaciones as f64 / mejor.as_secs_f64()
}

/// Imprime la comparación de los dos inventarios para un escenario.
fn escenario(titulo: &str, prueba: Prueba) {
    println!("\n{titulo}");
    println!(
        "{:>6} {:>16} {:>16} {:>8}",
        "hilos", "global (op/s)", "por zona (op/s)", "mejora"
    );
    for hilos in HILOS {
        let global = rendimiento(inventario_global, hilos, prueba);
        let por_zona = rendimiento(inventario_por_zona, hilos, prueba);
        println!(
            "{hilos:>6} {global:>16.0} {por_zona:>16.0} {:>7.2}x",
            por_zona / global
        );
    }
}

fn main() {
    let nucleos = thread::available_parallelism().map_or(1, |n| n.get());
    println!("Núcleos disponibles: {nucleos}");
    escenario(
        "Reservar y liberar, cada hilo en su propia zona",
        Prueba {
            zona_de: |hilo| hilo % ZONAS,
            vueltas: 20_000,
            consultar: false,
        },
    );
    escenario(
        "Reservar y liberar, todos los hilos en la misma zona",
        Prueba {
            zona_de: |_| 0,
            vueltas: 20_000,
            consultar: false,
        },
    );
    escenario(
        "Reservar, liberar y contar libres, cada hilo en su propia zona",
        Prueba {
            zona_de: |hilo| hilo % ZONAS,
            vueltas: 2_000,
            consultar: true,
        },
    );
}
