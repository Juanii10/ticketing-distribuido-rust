//! Pruebas de concurrencia del inventario con un candado por zona.
use inventario::almacen_inventario::AlmacenInventario;
use inventario::asiento_id::AsientoId;
use inventario::error_inventario::ErrorInventario;
use inventario::inventario_por_zona::InventarioPorZona;
use inventario::reserva_id::ReservaId;
use inventario::zona::Zona;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

/// Cantidad de hilos que compiten en las pruebas.
const HILOS: u16 = 32;

/// Dos zonas de 2 filas por 8 asientos: 32 asientos en total.
fn inventario_de_prueba() -> InventarioPorZona {
    InventarioPorZona::nuevo(vec![Zona::nueva(2, 8), Zona::nueva(2, 8)])
}

#[test]
fn con_muchos_hilos_pidiendo_el_mismo_asiento_solo_uno_lo_consigue() {
    let inventario = inventario_de_prueba();
    let asiento = AsientoId::nuevo(1, 0, 0);
    let largada = Arc::new(Barrier::new(HILOS as usize));
    let hilos: Vec<_> = (0..HILOS)
        .map(|n| {
            let inventario = inventario.clone();
            let largada = Arc::clone(&largada);
            thread::spawn(move || {
                largada.wait();
                inventario.reservar(ReservaId(n as u64), &[asiento])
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
fn pedidos_que_cruzan_zonas_en_orden_opuesto_no_se_traban() {
    const VUELTAS: u64 = 20_000;
    let inventario = inventario_de_prueba();
    let (aviso, espera) = mpsc::channel();
    let largada = Arc::new(Barrier::new(2));
    // El hilo 0 pide primero la zona 0 y después la 1; el hilo 1, al revés.
    let pedidos = [
        [AsientoId::nuevo(0, 0, 0), AsientoId::nuevo(1, 0, 0)],
        [AsientoId::nuevo(1, 0, 0), AsientoId::nuevo(0, 0, 0)],
    ];
    for (n, pedido) in pedidos.into_iter().enumerate() {
        let inventario = inventario.clone();
        let aviso = aviso.clone();
        let largada = Arc::clone(&largada);
        thread::spawn(move || {
            largada.wait();
            for vuelta in 0..VUELTAS {
                let reserva = ReservaId(vuelta * 2 + n as u64);
                if inventario.reservar(reserva, &pedido).is_ok() {
                    inventario.liberar(reserva).unwrap();
                }
            }
            aviso.send(()).unwrap();
        });
    }
    for _ in 0..2 {
        espera
            .recv_timeout(Duration::from_secs(20))
            .expect("los hilos se trabaron: posible deadlock entre zonas");
    }
    assert_eq!(inventario.libres(), 32);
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
                let mut logrados = Vec::new();
                while let Some(asientos) = inventario.sugerir(3) {
                    let reserva = ReservaId(proxima_reserva.fetch_add(1, Ordering::SeqCst));
                    if inventario.reservar(reserva, &asientos).is_ok() {
                        logrados.extend(asientos);
                    }
                }
                logrados
            })
        })
        .collect();
    let todos: Vec<AsientoId> = hilos.into_iter().flat_map(|h| h.join().unwrap()).collect();
    let distintos: HashSet<_> = todos.iter().collect();
    assert_eq!(distintos.len(), todos.len());
    assert_eq!(todos.len() + inventario.libres(), 32);
}
