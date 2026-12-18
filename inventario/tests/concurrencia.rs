//! Pruebas de concurrencia: muchos hilos usando el mismo inventario a la vez.
use inventario::almacen_inventario::AlmacenInventario;
use inventario::asiento_id::AsientoId;
use inventario::error_inventario::ErrorInventario;
use inventario::evento::Evento;
use inventario::inventario_global::InventarioGlobal;
use inventario::reserva_id::ReservaId;
use inventario::zona::Zona;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

/// Cantidad de hilos que compiten en las pruebas.
const HILOS: u16 = 32;

/// Inventario de prueba: una zona de 4 filas por 8 asientos (32 asientos).
fn inventario_de_prueba() -> InventarioGlobal {
    InventarioGlobal::nuevo(Evento::nuevo(1, "Final", vec![Zona::nueva(4, 8)]))
}

#[test]
fn con_muchos_hilos_pidiendo_el_mismo_asiento_solo_uno_lo_consigue() {
    let inventario = inventario_de_prueba();
    let largada = Arc::new(Barrier::new(usize::from(HILOS)));
    let asiento = AsientoId::nuevo(0, 0, 0);

    let hilos: Vec<_> = (0..u64::from(HILOS))
        .map(|n| {
            let inventario = inventario.clone();
            let largada = Arc::clone(&largada);
            thread::spawn(move || {
                largada.wait();
                inventario.reservar(ReservaId(n), &[asiento])
            })
        })
        .collect();

    let resultados: Vec<_> = hilos.into_iter().map(|h| h.join().unwrap()).collect();
    let ganadores = resultados.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ganadores, 1);
    assert!(
        resultados
            .iter()
            .filter(|r| r.is_err())
            .all(|r| *r == Err(ErrorInventario::AsientoOcupado(asiento)))
    );
    assert_eq!(inventario.libres(), 31);
}

#[test]
fn hilos_que_piden_asientos_distintos_lo_consiguen_todos() {
    let inventario = inventario_de_prueba();

    let hilos: Vec<_> = (0..HILOS)
        .map(|n| {
            let inventario = inventario.clone();
            thread::spawn(move || {
                let asiento = AsientoId::nuevo(0, n / 8, n % 8);
                inventario.reservar(ReservaId(u64::from(n)), &[asiento])
            })
        })
        .collect();

    for hilo in hilos {
        assert_eq!(hilo.join().unwrap(), Ok(()));
    }
    assert_eq!(inventario.libres(), 0);
}

#[test]
fn sugerir_y_reservar_en_paralelo_nunca_reparte_un_asiento_dos_veces() {
    let inventario = inventario_de_prueba();
    let proxima_reserva = Arc::new(AtomicU64::new(0));

    let hilos: Vec<_> = (0..8)
        .map(|_| {
            let inventario = inventario.clone();
            let proxima_reserva = Arc::clone(&proxima_reserva);
            thread::spawn(move || {
                let mut conseguidos = Vec::new();
                while let Some(asientos) = inventario.sugerir(2) {
                    let reserva = ReservaId(proxima_reserva.fetch_add(1, Ordering::SeqCst));
                    if inventario.reservar(reserva, &asientos).is_ok() {
                        conseguidos.extend(asientos);
                    }
                }
                conseguidos
            })
        })
        .collect();

    let todos: Vec<AsientoId> = hilos.into_iter().flat_map(|h| h.join().unwrap()).collect();
    let distintos: HashSet<AsientoId> = todos.iter().copied().collect();
    assert_eq!(todos.len(), distintos.len());
    assert_eq!(todos.len(), 32);
    assert_eq!(inventario.libres(), 0);
}
