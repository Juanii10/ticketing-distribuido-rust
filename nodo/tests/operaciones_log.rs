//! Tests de las operaciones del log: cada una vuelve igual después de escribirse y parsearse,
//! que es como se guarda en disco y como viaja entre nodos dentro de `REPLICAR`.

use inventario::asiento_id::AsientoId;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;

#[test]
fn las_operaciones_del_log_van_y_vuelven_igual() {
    let operaciones = [
        Operacion::Reservar {
            id_pedido: "p-18".to_string(),
            evento: 7,
            reserva: 18,
            duracion_ms: 300_000,
            asientos: vec![AsientoId::nuevo(0, 2, 5), AsientoId::nuevo(0, 2, 6)],
        },
        Operacion::Preparar {
            reserva: 18,
            operacion_id: "op-abc".to_string(),
            email: "ana@mail.com".to_string(),
            monto: 150_000,
            en_ms: 0,
        },
        Operacion::Confirmar {
            reserva: 18,
            en_ms: 0,
        },
        Operacion::Abortar { reserva: 20 },
        Operacion::Terminar { reserva: 18 },
        Operacion::Liberar {
            reserva: 19,
            motivo: MotivoLiberacion::Vencio,
        },
        Operacion::Vacia,
    ];
    for operacion in operaciones {
        assert_eq!(Operacion::parsear(&operacion.to_string()), Ok(operacion));
    }
}

#[test]
fn los_pasos_de_una_compra_se_escriben_como_los_muestra_el_log() {
    let preparar = Operacion::Preparar {
        reserva: 18,
        operacion_id: "op-abc".to_string(),
        email: "ana@mail.com".to_string(),
        monto: 150_000,
        en_ms: 1_700_000_000_000,
    };
    assert_eq!(
        preparar.to_string(),
        "PREPARAR 18 op-abc ana@mail.com 150000 1700000000000"
    );
    let confirmar = Operacion::Confirmar {
        reserva: 18,
        en_ms: 1_700_000_000_500,
    };
    assert_eq!(confirmar.to_string(), "CONFIRMAR 18 1700000000500");
    assert_eq!(Operacion::Abortar { reserva: 18 }.to_string(), "ABORTAR 18");
    assert_eq!(
        Operacion::Terminar { reserva: 18 }.to_string(),
        "TERMINAR 18"
    );
}

#[test]
fn una_reserva_se_escribe_con_sus_asientos_y_viaja_dentro_de_replicar() {
    let operacion = Operacion::Reservar {
        id_pedido: "p-18".to_string(),
        evento: 7,
        reserva: 18,
        duracion_ms: 1_000,
        asientos: vec![AsientoId::nuevo(0, 2, 5), AsientoId::nuevo(0, 2, 6)],
    };
    assert_eq!(operacion.to_string(), "RESERVAR p-18 7 18 1000 0-2-5 0-2-6");
    let mensaje = MensajeNodo::Replicar {
        id: 1,
        epoca: 3,
        seq_anterior: 17,
        epoca_anterior: 3,
        confirmado: 17,
        entradas: vec![(3, operacion.clone())],
    };
    let Ok(MensajeNodo::Replicar { entradas, .. }) = MensajeNodo::parsear(&mensaje.to_string())
    else {
        panic!("no se parseó el REPLICAR");
    };
    assert_eq!(entradas, vec![(3, operacion)]);
}

#[test]
fn las_operaciones_mal_formadas_se_rechazan() {
    assert!(Operacion::parsear("RESERVAR p-18 7 18 1000").is_err());
    assert!(Operacion::parsear("RESERVAR p-18 7 18 1000 0-2").is_err());
    // sin el id de pedido
    assert!(Operacion::parsear("RESERVAR 7 18 1000 0-2-5").is_err());
    assert!(Operacion::parsear("VALIDAR 18 0-2-5").is_err());
    assert!(Operacion::parsear("PREPARAR 18 op ana@mail.com").is_err());
    assert!(Operacion::parsear("TERMINAR").is_err());
    assert!(Operacion::parsear("ABORTAR 18 RECHAZADO").is_err());
    assert!(Operacion::parsear("LIBERAR 18 PORQUE_SI").is_err());
    assert!(Operacion::parsear("VENDER 18").is_err());
}
