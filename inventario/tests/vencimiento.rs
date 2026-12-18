//! Pruebas de vencimiento de reservas con varios hilos.
use inventario::almacen_inventario::AlmacenInventario;
use inventario::asiento_id::AsientoId;
use inventario::barredor::Barredor;
use inventario::inventario_con_vencimiento::InventarioConVencimiento;
use inventario::inventario_por_zona::InventarioPorZona;
use inventario::reserva_id::ReservaId;
use inventario::zona::Zona;
use std::collections::HashSet;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

/// Inventario de 32 asientos (4 filas de 8) cuyas reservas duran `plazo`.
fn inventario_de_prueba(plazo: Duration) -> Arc<InventarioConVencimiento<InventarioPorZona>> {
    let zonas = InventarioPorZona::nuevo(vec![Zona::nueva(4, 8)]);
    Arc::new(InventarioConVencimiento::nuevo(zonas, plazo))
}

#[test]
fn el_barredor_libera_las_reservas_que_nadie_confirma() {
    let inventario = inventario_de_prueba(Duration::from_millis(50));
    let barredor = Barredor::iniciar(Arc::clone(&inventario), Duration::from_millis(10));
    let asientos = inventario.sugerir(4).expect("hay lugar");
    inventario.reservar(ReservaId(1), &asientos).unwrap();
    assert_eq!(inventario.libres(), 28);

    let limite = Instant::now() + Duration::from_secs(5);
    while inventario.libres() < 32 && Instant::now() < limite {
        thread::sleep(Duration::from_millis(10));
    }
    barredor.detener();
    assert_eq!(inventario.libres(), 32);
}

#[test]
fn confirmar_y_vencer_a_la_vez_deciden_cada_reserva_una_sola_vez() {
    let plazo = Duration::from_secs(10);
    let inventario = inventario_de_prueba(plazo);
    let t0 = Instant::now();
    for n in 0..32u16 {
        let asiento = AsientoId::nuevo(0, n / 8, n % 8);
        inventario
            .reservar_en(ReservaId(n as u64), &[asiento], t0)
            .unwrap();
    }
    let largada = Arc::new(Barrier::new(2));

    let confirmador = {
        let inventario = Arc::clone(&inventario);
        let largada = Arc::clone(&largada);
        thread::spawn(move || {
            largada.wait();
            let antes_del_plazo = t0 + plazo - Duration::from_millis(1);
            (0..32u64)
                .filter(|&n| {
                    inventario
                        .confirmar_en(ReservaId(n), antes_del_plazo)
                        .is_ok()
                })
                .map(ReservaId)
                .collect::<HashSet<_>>()
        })
    };
    let barrendero = {
        let inventario = Arc::clone(&inventario);
        let largada = Arc::clone(&largada);
        thread::spawn(move || {
            largada.wait();
            inventario.vencer(t0 + plazo)
        })
    };

    let confirmadas = confirmador.join().unwrap();
    let vencidas: HashSet<ReservaId> = barrendero.join().unwrap().into_iter().collect();
    assert!(confirmadas.is_disjoint(&vencidas));
    assert_eq!(confirmadas.len() + vencidas.len(), 32);
    assert_eq!(inventario.libres(), vencidas.len());
}
