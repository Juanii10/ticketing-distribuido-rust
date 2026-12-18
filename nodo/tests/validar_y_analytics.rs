//! Tests de `VALIDAR` y `ANALYTICS` dentro del nodo: una entrada solo se usa una vez, el estado
//! que lo recuerda es el replicado (así sobrevive a un cambio de líder), el molinete que repite
//! su pedido con el mismo id recibe lo mismo, y las ventas se cuentan al confirmar cada compra.

use analytics::resumen_ventas::ResumenVentas;
use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::comando::Comando;
use nodo::decision::Decision;
use nodo::entrada_id::EntradaId;
use nodo::error_aplicar::ErrorAplicar;
use nodo::estado_replicado::EstadoReplicado;
use nodo::operacion::Operacion;
use nodo::pedido::Pedido;
use nodo::respuesta::Respuesta;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;

/// Estado con dos eventos de una fila de cinco asientos.
fn estado() -> EstadoReplicado {
    EstadoReplicado::nuevo(vec![
        Evento::nuevo(7, "Uno", vec![Zona::nueva(1, 5)]),
        Evento::nuevo(8, "Dos", vec![Zona::nueva(1, 5)]),
    ])
}

/// Asiento `numero` de la única fila.
fn asiento(numero: u16) -> AsientoId {
    AsientoId::nuevo(0, 0, numero)
}

/// Aplica la compra completa de dos asientos del evento dado, desde el asiento `primero`.
fn comprar_desde(
    estado: &mut EstadoReplicado,
    evento: u32,
    reserva: u64,
    primero: u16,
    monto: u64,
) {
    let operaciones = [
        Operacion::Reservar {
            id_pedido: format!("p-{reserva}"),
            evento,
            reserva,
            duracion_ms: 500,
            asientos: vec![asiento(primero), asiento(primero + 1)],
        },
        Operacion::Preparar {
            reserva,
            operacion_id: format!("op-{reserva}"),
            email: "ana@mail.com".to_string(),
            monto,
            en_ms: 0,
        },
        Operacion::Confirmar { reserva, en_ms: 0 },
        Operacion::Terminar { reserva },
    ];
    for operacion in &operaciones {
        estado.aplicar(operacion).unwrap();
    }
}

/// Compra los asientos 0 y 1.
fn comprar(estado: &mut EstadoReplicado, evento: u32, reserva: u64, monto: u64) {
    comprar_desde(estado, evento, reserva, 0, monto);
}

/// La entrada del asiento `numero` de la reserva.
fn entrada(reserva: u64, numero: u16) -> EntradaId {
    EntradaId {
        reserva,
        asiento: asiento(numero),
    }
}

/// Decide sobre el estado el `VALIDAR` de esa entrada que llega con ese id de pedido.
fn decidir(estado: &EstadoReplicado, id_pedido: &str, entrada: EntradaId) -> Decision {
    Pedido::Validar {
        id_pedido: id_pedido.to_string(),
        entrada,
    }
    .decidir(estado, 99, 0, 0, false)
}

/// La operación de validar esa entrada, pedida con ese id.
fn validar(id_pedido: &str, entrada: EntradaId) -> Operacion {
    Operacion::Validar {
        id_pedido: id_pedido.to_string(),
        reserva: entrada.reserva,
        asiento: entrada.asiento,
    }
}

#[test]
fn una_entrada_comprada_se_puede_usar_una_sola_vez() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    let e = entrada(1, 0);

    let decision = decidir(&estado, "m-1", e);
    assert_eq!(decision, Decision::Escribir(validar("m-1", e)));
    estado.aplicar(&validar("m-1", e)).unwrap();

    // otra lectura de la misma entrada es otro pedido: ya se usó
    assert_eq!(
        decidir(&estado, "m-2", e),
        Decision::Responder(Respuesta::EntradaYaUsada)
    );
    assert_eq!(
        estado.aplicar(&validar("m-2", e)),
        Err(ErrorAplicar::EntradaYaUsada(e))
    );
}

#[test]
fn validar_repetido_con_el_mismo_id_da_ok_y_con_otro_id_dice_que_ya_se_uso() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    let e = entrada(1, 0);
    estado.aplicar(&validar("m-1", e)).unwrap();

    // el molinete no supo si su pedido quedó y lo repite: es el mismo ingreso, no se escribe nada
    assert_eq!(
        decidir(&estado, "m-1", e),
        Decision::Responder(Respuesta::Ok)
    );
    assert_eq!(estado.pedido_que_uso(&e), Some("m-1"));
    assert_eq!(estado.ingresados(7), 1);

    assert_eq!(
        decidir(&estado, "m-2", e),
        Decision::Responder(Respuesta::EntradaYaUsada)
    );
}

#[test]
fn el_id_de_un_validar_vale_para_la_entrada_que_uso_y_no_para_otra() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    estado.aplicar(&validar("m-1", entrada(1, 0))).unwrap();
    // el mismo id con otra entrada no es un reintento: esa entrada todavía no entró
    assert_eq!(
        decidir(&estado, "m-1", entrada(1, 1)),
        Decision::Escribir(validar("m-1", entrada(1, 1)))
    );
}

#[test]
fn usar_una_entrada_no_gasta_las_otras_de_la_misma_compra() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    estado.aplicar(&validar("m-1", entrada(1, 0))).unwrap();
    assert_eq!(
        decidir(&estado, "m-2", entrada(1, 1)),
        Decision::Escribir(validar("m-2", entrada(1, 1)))
    );
}

#[test]
fn una_entrada_que_no_se_compro_no_existe() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    // asiento 4 no es de la reserva 1; reserva 50 no existe
    for e in [entrada(1, 4), entrada(50, 0)] {
        assert_eq!(
            decidir(&estado, "m-1", e),
            Decision::Responder(Respuesta::EntradaInexistente)
        );
        assert_eq!(
            estado.aplicar(&validar("m-1", e)),
            Err(ErrorAplicar::EntradaInexistente(e))
        );
    }
}

/// `PREPARAR` de la reserva 1.
fn preparar() -> Operacion {
    Operacion::Preparar {
        reserva: 1,
        operacion_id: "op-1".to_string(),
        email: "ana@mail.com".to_string(),
        monto: 3_000,
        en_ms: 0,
    }
}

#[test]
fn una_reserva_sin_confirmar_todavia_no_da_entradas() {
    let mut estado = estado();
    estado
        .aplicar(&Operacion::Reservar {
            id_pedido: "p-1".to_string(),
            evento: 7,
            reserva: 1,
            duracion_ms: 500,
            asientos: vec![asiento(0)],
        })
        .unwrap();
    assert_eq!(
        decidir(&estado, "m-1", entrada(1, 0)),
        Decision::Responder(Respuesta::EntradaInexistente)
    );
    // en la fase 1 todavía no se sabe si la compra sale: tampoco
    estado.aplicar(&preparar()).unwrap();
    assert_eq!(
        decidir(&estado, "m-1", entrada(1, 0)),
        Decision::Responder(Respuesta::EntradaInexistente)
    );
    // y si se aborta, nunca la va a dar
    estado.aplicar(&Operacion::Abortar { reserva: 1 }).unwrap();
    assert_eq!(
        decidir(&estado, "m-1", entrada(1, 0)),
        Decision::Responder(Respuesta::EntradaInexistente)
    );
}

#[test]
fn la_entrada_existe_desde_el_commit_de_la_compra() {
    let mut estado = estado();
    estado
        .aplicar(&Operacion::Reservar {
            id_pedido: "p-1".to_string(),
            evento: 7,
            reserva: 1,
            duracion_ms: 500,
            asientos: vec![asiento(0), asiento(1)],
        })
        .unwrap();
    estado.aplicar(&preparar()).unwrap();
    estado
        .aplicar(&Operacion::Confirmar {
            reserva: 1,
            en_ms: 0,
        })
        .unwrap();
    // la venta está hecha aunque la compra no haya terminado: la entrada vale
    assert!(estado.entrada_existe(&entrada(1, 0)));
    assert_eq!(
        decidir(&estado, "m-1", entrada(1, 0)),
        Decision::Escribir(validar("m-1", entrada(1, 0)))
    );
    estado.aplicar(&Operacion::Terminar { reserva: 1 }).unwrap();
    assert!(estado.entrada_existe(&entrada(1, 1)));
    assert_eq!(
        decidir(&estado, "m-2", entrada(1, 1)),
        Decision::Escribir(validar("m-2", entrada(1, 1)))
    );
}

#[test]
fn una_replica_que_aplica_el_mismo_log_recuerda_las_entradas_usadas() {
    // el líder nuevo tras una caída es una réplica: tiene que saber qué entradas ya se usaron
    // y con qué pedido, para contestarle lo mismo al molinete que reintenta
    let log = [
        Operacion::Reservar {
            id_pedido: "p-1".to_string(),
            evento: 7,
            reserva: 1,
            duracion_ms: 500,
            asientos: vec![asiento(0), asiento(1)],
        },
        Operacion::Preparar {
            reserva: 1,
            operacion_id: "op-1".to_string(),
            email: "ana@mail.com".to_string(),
            monto: 3_000,
            en_ms: 0,
        },
        Operacion::Confirmar {
            reserva: 1,
            en_ms: 0,
        },
        Operacion::Terminar { reserva: 1 },
        validar("m-1", entrada(1, 0)),
    ];
    let mut replica = estado();
    for operacion in &log {
        replica.aplicar(operacion).unwrap();
    }
    assert!(replica.entrada_usada(&entrada(1, 0)));
    assert_eq!(
        decidir(&replica, "m-2", entrada(1, 0)),
        Decision::Responder(Respuesta::EntradaYaUsada)
    );
    assert_eq!(
        decidir(&replica, "m-1", entrada(1, 0)),
        Decision::Responder(Respuesta::Ok)
    );
    assert_eq!(
        replica.ventas(7),
        ResumenVentas {
            entradas: 2,
            ingresos: 3_000
        }
    );
}

#[test]
fn las_ventas_se_cuentan_al_confirmar_y_por_evento() {
    let mut estado = estado();
    assert_eq!(estado.ventas(7), ResumenVentas::default());

    // reservada y liberada sin comprar: no es una venta
    estado
        .aplicar(&Operacion::Reservar {
            id_pedido: "p-1".to_string(),
            evento: 7,
            reserva: 1,
            duracion_ms: 500,
            asientos: vec![asiento(0), asiento(1)],
        })
        .unwrap();
    assert_eq!(estado.ventas(7), ResumenVentas::default());
    estado
        .aplicar(&Operacion::Liberar {
            reserva: 1,
            motivo: nodo::motivo_liberacion::MotivoLiberacion::Cancelado,
        })
        .unwrap();
    assert_eq!(estado.ventas(7), ResumenVentas::default());

    comprar(&mut estado, 7, 2, 3_000);
    comprar(&mut estado, 8, 3, 500);
    comprar_desde(&mut estado, 7, 4, 2, 1_000);
    assert_eq!(
        estado.ventas(7),
        ResumenVentas {
            entradas: 4,
            ingresos: 4_000
        }
    );
    assert_eq!(
        estado.ventas(8),
        ResumenVentas {
            entradas: 2,
            ingresos: 500
        }
    );
}

#[test]
fn la_venta_se_cuenta_con_el_commit_y_una_compra_abortada_no_cuenta() {
    let mut estado = estado();
    let reservar = |reserva: u64, numero: u16| Operacion::Reservar {
        id_pedido: format!("p-{reserva}"),
        evento: 7,
        reserva,
        duracion_ms: 500,
        asientos: vec![asiento(numero)],
    };
    let preparar = |reserva: u64| Operacion::Preparar {
        reserva,
        operacion_id: format!("op-{reserva}"),
        email: "ana@mail.com".to_string(),
        monto: 2_000,
        en_ms: 0,
    };
    estado.aplicar(&reservar(1, 0)).unwrap();
    estado.aplicar(&preparar(1)).unwrap();
    assert_eq!(estado.ventas(7), ResumenVentas::default());
    estado
        .aplicar(&Operacion::Confirmar {
            reserva: 1,
            en_ms: 0,
        })
        .unwrap();
    let una_venta = ResumenVentas {
        entradas: 1,
        ingresos: 2_000,
    };
    assert_eq!(estado.ventas(7), una_venta);
    // que la compra termine no la cuenta de nuevo
    estado.aplicar(&Operacion::Terminar { reserva: 1 }).unwrap();
    assert_eq!(estado.ventas(7), una_venta);

    estado.aplicar(&reservar(2, 1)).unwrap();
    estado.aplicar(&preparar(2)).unwrap();
    estado.aplicar(&Operacion::Abortar { reserva: 2 }).unwrap();
    estado.aplicar(&Operacion::Terminar { reserva: 2 }).unwrap();
    assert_eq!(estado.ventas(7), una_venta);
}

#[test]
fn validar_no_cambia_las_ventas() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    let antes = estado.ventas(7);
    estado.aplicar(&validar("m-1", entrada(1, 0))).unwrap();
    assert_eq!(estado.ventas(7), antes);
}

#[test]
fn el_protocolo_entiende_validar_y_analytics() {
    let validar = Comando::parsear("VALIDAR m-7 12-0-3-4").unwrap();
    assert_eq!(
        validar,
        Comando::Validar {
            id_pedido: "m-7".to_string(),
            entrada: EntradaId {
                reserva: 12,
                asiento: AsientoId::nuevo(0, 3, 4)
            }
        }
    );
    assert!(validar.es_escritura());
    assert_eq!(validar.to_string(), "VALIDAR m-7 12-0-3-4");

    let analytics = Comando::parsear("ANALYTICS 7").unwrap();
    assert_eq!(analytics, Comando::Analytics { evento: 7 });
    assert!(!analytics.es_escritura());
    assert_eq!(analytics.to_string(), "ANALYTICS 7");

    for mal in [
        "VALIDAR",
        "VALIDAR 12-0-3-4",
        "VALIDAR m-7 e0",
        "VALIDAR m-7 1-2-3",
        "VALIDAR m|7 12-0-3-4",
        "ANALYTICS",
        "ANALYTICS x",
    ] {
        assert!(Comando::parsear(mal).is_err(), "{mal}");
    }
}

#[test]
fn las_respuestas_nuevas_van_y_vuelven_igual() {
    let analytics = Respuesta::Analytics {
        ventas: ResumenVentas {
            entradas: 4,
            ingresos: 4_000,
        },
        ingresados: 3,
    };
    assert_eq!(
        analytics.to_string(),
        "OK entradas=4 ingresos=4000 ingresados=3"
    );
    for respuesta in [
        analytics,
        Respuesta::Analytics {
            ventas: ResumenVentas::default(),
            ingresados: 0,
        },
        Respuesta::EntradaInexistente,
        Respuesta::EntradaYaUsada,
    ] {
        assert_eq!(Respuesta::parsear(&respuesta.to_string()), Ok(respuesta));
    }
}

#[test]
fn los_ingresados_se_cuentan_por_evento_y_una_sola_vez_por_entrada() {
    let mut estado = estado();
    comprar(&mut estado, 7, 1, 3_000);
    comprar(&mut estado, 8, 2, 500);
    assert_eq!(estado.ingresados(7), 0);

    estado.aplicar(&validar("m-1", entrada(1, 0))).unwrap();
    estado.aplicar(&validar("m-2", entrada(1, 1))).unwrap();
    estado.aplicar(&validar("m-3", entrada(2, 0))).unwrap();
    // una entrada ya usada o inexistente no suma
    assert!(estado.aplicar(&validar("m-4", entrada(1, 0))).is_err());
    assert!(estado.aplicar(&validar("m-5", entrada(1, 4))).is_err());

    assert_eq!(estado.ingresados(7), 2);
    assert_eq!(estado.ingresados(8), 1);
}

#[test]
fn la_operacion_validar_va_y_vuelve_igual_por_el_log() {
    let operacion = validar("m-7", entrada(12, 3));
    assert_eq!(operacion.to_string(), "VALIDAR m-7 12 0-0-3");
    assert_eq!(Operacion::parsear(&operacion.to_string()), Ok(operacion));
}

#[test]
fn dos_molinetes_con_la_misma_entrada_solo_uno_entra() {
    // simula al líder: decide y aplica de a una, aunque lleguen juntos. Cada molinete hace su
    // propia lectura de la entrada, así que cada pedido tiene su id
    let estado = Arc::new(Mutex::new(estado()));
    comprar(&mut estado.lock().unwrap(), 7, 1, 3_000);
    let e = entrada(1, 0);
    let (enviar, recibir) = mpsc::channel();
    let hilos: Vec<_> = (0..8)
        .map(|molinete| {
            let (estado, enviar) = (Arc::clone(&estado), enviar.clone());
            thread::spawn(move || {
                let mut estado = estado.lock().unwrap();
                let respuesta = match decidir(&estado, &format!("m-{molinete}"), e) {
                    Decision::Escribir(operacion) => {
                        estado.aplicar(&operacion).unwrap();
                        Respuesta::Ok
                    }
                    Decision::Responder(respuesta) => respuesta,
                };
                enviar.send(respuesta).unwrap();
            })
        })
        .collect();
    drop(enviar);
    for hilo in hilos {
        hilo.join().unwrap();
    }
    let respuestas: Vec<Respuesta> = recibir.iter().collect();
    assert_eq!(
        respuestas.iter().filter(|r| **r == Respuesta::Ok).count(),
        1
    );
    assert_eq!(
        respuestas
            .iter()
            .filter(|r| **r == Respuesta::EntradaYaUsada)
            .count(),
        7
    );
}
