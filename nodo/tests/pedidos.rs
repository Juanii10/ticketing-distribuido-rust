//! Tests de las decisiones del líder sobre los pedidos de escritura: qué operación se escribe,
//! qué se rechaza y qué se responde sin escribir, siempre a partir del estado y sin red.

use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::decision::Decision;
use nodo::estado_replicado::EstadoReplicado;
use nodo::estado_reserva::EstadoReserva;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;
use nodo::pedido::Pedido;
use nodo::respuesta::Respuesta;

/// Hora del sistema "actual" de los tests. Solo sirve para fechar las ventas.
const AHORA: u64 = 10_000;
/// Duración que tendría una reserva nueva.
const DURACION: u64 = 300_000;

/// Estado con un evento de dos filas de tres asientos.
fn estado() -> EstadoReplicado {
    EstadoReplicado::nuevo(vec![Evento::nuevo(7, "Prueba", vec![Zona::nueva(2, 3)])])
}

/// Pedido de reserva de `cantidad` asientos de un evento, con ese id de pedido.
fn reservar(id_pedido: &str, evento: u32, cantidad: usize) -> Pedido {
    Pedido::Reservar {
        id_pedido: id_pedido.to_string(),
        evento,
        cantidad,
    }
}

/// Pedido de compra de la reserva con un `operacion_id`.
fn comprar(reserva: u64, operacion_id: &str) -> Pedido {
    Pedido::Comprar {
        reserva,
        operacion_id: operacion_id.to_string(),
        email: "ana@mail.com".to_string(),
        monto: 1_000,
    }
}

/// Atajo: decide con la reserva sin vencer y, si hay que escribir, aplica sobre el estado con
/// esa secuencia.
fn decidir_y_aplicar(estado: &mut EstadoReplicado, pedido: &Pedido, seq: u64) -> Decision {
    let decision = pedido.decidir(estado, seq, AHORA, DURACION, false);
    if let Decision::Escribir(operacion) = &decision {
        estado.aplicar(operacion).unwrap();
    }
    decision
}

#[test]
fn reservar_elige_asientos_contiguos_y_usa_la_secuencia_como_id() {
    let estado = estado();
    let pedido = reservar("p-5", 7, 2);
    assert_eq!(
        pedido.decidir(&estado, 5, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Reservar {
            id_pedido: "p-5".to_string(),
            evento: 7,
            reserva: 5,
            duracion_ms: DURACION,
            asientos: vec![AsientoId::nuevo(0, 0, 0), AsientoId::nuevo(0, 0, 1)],
        })
    );
}

#[test]
fn reservar_rechaza_evento_inexistente_cero_asientos_o_mas_de_los_que_hay() {
    let estado = estado();
    let casos = [
        reservar("p-5", 9, 1),
        reservar("p-5", 7, 0),
        reservar("p-5", 7, 7),
    ];
    for pedido in casos {
        assert!(matches!(
            pedido.decidir(&estado, 1, AHORA, DURACION, false),
            Decision::Responder(Respuesta::Rechazado(_))
        ));
    }
}

#[test]
fn reservar_repetido_con_el_mismo_id_devuelve_la_misma_reserva_sin_escribir() {
    let mut estado = estado();
    let primera = decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 2), 1);
    let Decision::Escribir(Operacion::Reservar { asientos, .. }) = primera else {
        panic!("la primera vez tenía que escribir: {primera:?}");
    };
    // el cliente no supo si quedó y repite el pedido: no se crea otra reserva
    assert_eq!(
        reservar("p-1", 7, 2).decidir(&estado, 2, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Reserva {
            id: 1,
            duracion_ms: DURACION,
            estado: EstadoReserva::Reservada,
            asientos,
        })
    );
    assert_eq!(estado.evento(7).unwrap().libres(), 4);
    // con otro id es otro pedido, y se lleva otros asientos
    assert!(matches!(
        reservar("p-2", 7, 2).decidir(&estado, 2, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Reservar { reserva: 2, .. })
    ));
}

#[test]
fn reservar_repetido_devuelve_la_reserva_como_esta_ahora() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    decidir_y_aplicar(&mut estado, &Pedido::Cancelar { reserva: 1 }, 2);
    // el reintento reconoce el pedido aunque la reserva ya no esté vigente: no reserva de nuevo
    assert!(matches!(
        reservar("p-1", 7, 1).decidir(&estado, 3, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Reserva {
            id: 1,
            estado: EstadoReserva::Cancelada(MotivoLiberacion::Cancelado),
            ..
        })
    ));
}

#[test]
fn comprar_una_reserva_anota_que_empieza_la_fase_1() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    assert_eq!(
        comprar(1, "op-1").decidir(&estado, 2, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Preparar {
            reserva: 1,
            operacion_id: "op-1".to_string(),
            email: "ana@mail.com".to_string(),
            monto: 1_000,
            en_ms: AHORA,
        })
    );
}

#[test]
fn comprar_repetido_con_el_mismo_operacion_id_responde_lo_mismo_sin_escribir() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    decidir_y_aplicar(&mut estado, &comprar(1, "op-1"), 2);
    let repetido = comprar(1, "op-1").decidir(&estado, 3, AHORA, DURACION, false);
    let Decision::Responder(Respuesta::Reserva { id, estado: e, .. }) = repetido else {
        panic!("tenía que responder sin escribir: {repetido:?}");
    };
    assert_eq!(id, 1);
    assert_eq!(e, EstadoReserva::Preparando);
    // el mismo id contra otra reserva también devuelve la original
    let otra = comprar(99, "op-1").decidir(&estado, 3, AHORA, DURACION, false);
    assert!(matches!(
        otra,
        Decision::Responder(Respuesta::Reserva { id: 1, .. })
    ));
    // y en cada punto de la compra devuelve cómo está, sin anotar nada
    for (pedido, esperado) in [
        (Pedido::Confirmar { reserva: 1 }, EstadoReserva::Confirmada),
        (Pedido::Terminar { reserva: 1 }, EstadoReserva::Terminada),
    ] {
        decidir_y_aplicar(&mut estado, &pedido, 3);
        let repetido = comprar(1, "op-1").decidir(&estado, 4, AHORA, DURACION, false);
        assert!(
            matches!(
                repetido,
                Decision::Responder(Respuesta::Reserva { id: 1, estado, .. }) if estado == esperado
            ),
            "{repetido:?}"
        );
    }
}

#[test]
fn comprar_rechaza_reserva_inexistente_vencida_o_ya_en_curso() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    assert!(matches!(
        comprar(8, "op-x").decidir(&estado, 2, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
    // el líder ya contó entera su duración: no se vende, aunque la liberación no esté escrita
    let vencida = comprar(1, "op-x").decidir(&estado, 2, AHORA, DURACION, true);
    assert_eq!(
        vencida,
        Decision::Responder(Respuesta::Rechazado("reserva 1 vencida".to_string()))
    );
    decidir_y_aplicar(&mut estado, &comprar(1, "op-1"), 2);
    assert!(matches!(
        comprar(1, "op-2").decidir(&estado, 3, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
}

#[test]
fn cancelar_libera_solo_desde_reservada() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    decidir_y_aplicar(&mut estado, &reservar("p-2", 7, 1), 2);
    assert_eq!(
        Pedido::Cancelar { reserva: 1 }.decidir(&estado, 3, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Liberar {
            reserva: 1,
            motivo: MotivoLiberacion::Cancelado,
        })
    );
    decidir_y_aplicar(&mut estado, &comprar(2, "op-2"), 3);
    // en PREPARANDO ya se les preguntó a pagos y a mail: la compra no se cancela
    assert!(matches!(
        Pedido::Cancelar { reserva: 2 }.decidir(&estado, 4, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
    decidir_y_aplicar(&mut estado, &Pedido::Confirmar { reserva: 2 }, 4);
    assert!(matches!(
        Pedido::Cancelar { reserva: 2 }.decidir(&estado, 5, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
}

/// Si la decisión es rechazar el pedido sin escribir nada.
fn rechazado(decision: Decision) -> bool {
    matches!(decision, Decision::Responder(Respuesta::Rechazado(_)))
}

#[test]
fn los_pedidos_internos_avanzan_la_compra_solo_desde_el_estado_correcto() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    // sin la fase 1 anotada no hay commit, abort ni fin
    for pedido in [
        Pedido::Confirmar { reserva: 1 },
        Pedido::Abortar { reserva: 1 },
        Pedido::Terminar { reserva: 1 },
    ] {
        assert!(rechazado(
            pedido.decidir(&estado, 2, AHORA, DURACION, false)
        ));
    }
    decidir_y_aplicar(&mut estado, &comprar(1, "op-1"), 2);
    // en la fase 1 se puede decidir para cualquiera de los dos lados, pero no terminar
    assert!(rechazado(
        Pedido::Terminar { reserva: 1 }.decidir(&estado, 3, AHORA, DURACION, false)
    ));
    assert_eq!(
        Pedido::Abortar { reserva: 1 }.decidir(&estado, 3, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Abortar { reserva: 1 })
    );
    assert_eq!(
        Pedido::Confirmar { reserva: 1 }.decidir(&estado, 3, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Confirmar {
            reserva: 1,
            en_ms: AHORA
        })
    );
    decidir_y_aplicar(&mut estado, &Pedido::Confirmar { reserva: 1 }, 3);
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Confirmada);
    assert_eq!(estado.pendientes(), vec![1]);
    assert_eq!(
        Pedido::Terminar { reserva: 1 }.decidir(&estado, 4, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Terminar { reserva: 1 })
    );
    decidir_y_aplicar(&mut estado, &Pedido::Terminar { reserva: 1 }, 4);
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Terminada);
    assert!(estado.pendientes().is_empty());
    // lo que ya terminó no termina de nuevo
    assert!(rechazado(
        Pedido::Terminar { reserva: 1 }.decidir(&estado, 5, AHORA, DURACION, false)
    ));
}

#[test]
fn de_la_fase_1_sale_una_sola_decision() {
    // dos tareas siguen la misma compra y llegan con resultados distintos: vale el primero que
    // se anota, sea cual sea, y el otro se rechaza
    for (primero, segundo) in [
        (
            Pedido::Confirmar { reserva: 1 },
            Pedido::Abortar { reserva: 1 },
        ),
        (
            Pedido::Abortar { reserva: 1 },
            Pedido::Confirmar { reserva: 1 },
        ),
    ] {
        let mut estado = estado();
        decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
        decidir_y_aplicar(&mut estado, &comprar(1, "op-1"), 2);
        decidir_y_aplicar(&mut estado, &primero, 3);
        let decidido = estado.reserva(1).unwrap().estado;
        assert!(decidido.decidida());
        assert!(rechazado(
            segundo.decidir(&estado, 4, AHORA, DURACION, false)
        ));
        assert!(rechazado(
            primero.decidir(&estado, 4, AHORA, DURACION, false)
        ));
        assert_eq!(estado.reserva(1).unwrap().estado, decidido);
    }
}

#[test]
fn una_compra_abortada_libera_los_asientos_y_despues_termina() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 2), 1);
    decidir_y_aplicar(&mut estado, &comprar(1, "op-1"), 2);
    decidir_y_aplicar(&mut estado, &Pedido::Abortar { reserva: 1 }, 3);
    let cancelada = EstadoReserva::Cancelada(MotivoLiberacion::Rechazado);
    assert_eq!(estado.reserva(1).unwrap().estado, cancelada);
    assert_eq!(estado.evento(7).unwrap().libres(), 6);
    // falta que pagos y mail contesten el ABORT: la compra sigue entre las pendientes
    assert_eq!(estado.pendientes(), vec![1]);
    assert_eq!(
        Pedido::Terminar { reserva: 1 }.decidir(&estado, 4, AHORA, DURACION, false),
        Decision::Escribir(Operacion::Terminar { reserva: 1 })
    );
    decidir_y_aplicar(&mut estado, &Pedido::Terminar { reserva: 1 }, 4);
    assert_eq!(estado.reserva(1).unwrap().estado, cancelada);
    assert!(estado.pendientes().is_empty());
    // al que repite el COMPRAR se le contesta cómo quedó
    let repetido = comprar(1, "op-1").decidir(&estado, 5, AHORA, DURACION, false);
    assert!(
        matches!(
            repetido,
            Decision::Responder(Respuesta::Reserva { id: 1, estado, .. }) if estado == cancelada
        ),
        "{repetido:?}"
    );
}

#[test]
fn vencer_solo_libera_reservas_sin_comprar_cuyo_plazo_paso() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    // todavía no venció
    assert!(matches!(
        Pedido::Vencer { reserva: 1 }.decidir(&estado, 2, AHORA, DURACION, false),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
    // venció
    assert_eq!(
        Pedido::Vencer { reserva: 1 }.decidir(&estado, 2, AHORA, DURACION, true),
        Decision::Escribir(Operacion::Liberar {
            reserva: 1,
            motivo: MotivoLiberacion::Vencio,
        })
    );
    // una reserva que se está comprando ya no vence, aunque haya pasado el plazo
    decidir_y_aplicar(&mut estado, &comprar(1, "op-1"), 2);
    assert!(matches!(
        Pedido::Vencer { reserva: 1 }.decidir(&estado, 3, AHORA, DURACION, true),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
}

#[test]
fn la_hora_del_sistema_no_decide_ningun_vencimiento() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    // la hora del sistema puede estar tan adelantada como se quiera: si el líder no terminó de
    // contar la duración, la reserva no venció
    let tarde = u64::MAX;
    assert!(matches!(
        Pedido::Vencer { reserva: 1 }.decidir(&estado, 2, tarde, DURACION, false),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
    assert!(matches!(
        comprar(1, "op-1").decidir(&estado, 2, tarde, DURACION, false),
        Decision::Escribir(Operacion::Preparar { reserva: 1, .. })
    ));
    // y puede estar atrasada: si el líder ya la contó, venció
    assert!(matches!(
        comprar(1, "op-1").decidir(&estado, 2, 0, DURACION, true),
        Decision::Responder(Respuesta::Rechazado(_))
    ));
    assert_eq!(
        Pedido::Vencer { reserva: 1 }.decidir(&estado, 2, 0, DURACION, true),
        Decision::Escribir(Operacion::Liberar {
            reserva: 1,
            motivo: MotivoLiberacion::Vencio,
        })
    );
}

#[test]
fn una_reserva_vencida_y_sin_liberar_todavia_se_puede_cancelar() {
    let mut estado = estado();
    decidir_y_aplicar(&mut estado, &reservar("p-1", 7, 1), 1);
    // cancelar libera los asientos igual que el vencimiento: no hace falta mirar la cuenta
    assert_eq!(
        Pedido::Cancelar { reserva: 1 }.decidir(&estado, 2, AHORA, DURACION, true),
        Decision::Escribir(Operacion::Liberar {
            reserva: 1,
            motivo: MotivoLiberacion::Cancelado,
        })
    );
}
