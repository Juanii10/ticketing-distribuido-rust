//! Con muchos hilos registrando a la vez, las dos alternativas no pierden ni inventan ventas.

use analytics::analytics::Analytics;
use analytics::consulta_bajo_demanda::ConsultaBajoDemanda;
use analytics::contadores_atomicos::ContadoresAtomicos;
use analytics::resumen_ventas::ResumenVentas;
use analytics::venta::Venta;
use std::sync::Arc;
use std::thread;

/// Hilos que venden a la vez.
const HILOS: u64 = 8;
/// Ventas por hilo.
const VENTAS: u64 = 5_000;

/// Cada hilo registra `VENTAS` ventas de 2 entradas y 1.000 centavos en el evento 1,
/// y una más en el evento 2; después se verifican los totales exactos.
fn probar(analytics: Arc<dyn Analytics>) {
    let hilos: Vec<_> = (0..HILOS)
        .map(|_| {
            let analytics = Arc::clone(&analytics);
            thread::spawn(move || {
                for _ in 0..VENTAS {
                    analytics.registrar(Venta {
                        evento: 1,
                        entradas: 2,
                        monto: 1_000,
                    });
                }
                analytics.registrar(Venta {
                    evento: 2,
                    entradas: 1,
                    monto: 50,
                });
            })
        })
        .collect();
    for hilo in hilos {
        hilo.join().unwrap();
    }
    assert_eq!(
        analytics.consultar(1),
        ResumenVentas {
            entradas: HILOS * VENTAS * 2,
            ingresos: HILOS * VENTAS * 1_000
        }
    );
    assert_eq!(
        analytics.consultar(2),
        ResumenVentas {
            entradas: HILOS,
            ingresos: HILOS * 50
        }
    );
    assert_eq!(analytics.consultar(3), ResumenVentas::default());
}

#[test]
fn los_contadores_atomicos_no_pierden_ventas() {
    probar(Arc::new(ContadoresAtomicos::nuevo([1, 2])));
}

#[test]
fn la_consulta_bajo_demanda_no_pierde_ventas() {
    probar(Arc::new(ConsultaBajoDemanda::nuevo()));
}

#[test]
fn la_respuesta_sigue_el_formato_del_protocolo() {
    let resumen = ResumenVentas {
        entradas: 3,
        ingresos: 4_500,
    };
    assert_eq!(resumen.respuesta(), "OK entradas=3 ingresos=4500");
}

#[test]
fn un_evento_que_los_contadores_no_conocen_se_ignora() {
    let contadores = ContadoresAtomicos::nuevo([1]);
    contadores.registrar(Venta {
        evento: 9,
        entradas: 1,
        monto: 10,
    });
    assert_eq!(contadores.consultar(9), ResumenVentas::default());
}
