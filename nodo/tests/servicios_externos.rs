//! Tests de lo que el nodo entiende de los servicios externos y de las entradas que genera.

use inventario::asiento_id::AsientoId;
use nodo::estado_reserva::EstadoReserva;
use nodo::pago::Pago;
use nodo::reserva::Reserva;
use nodo::respuesta_externa::RespuestaExterna;

#[test]
fn las_respuestas_de_pagos_y_de_mail_se_interpretan() {
    assert_eq!(
        RespuestaExterna::parsear("READY\n"),
        RespuestaExterna::Ready
    );
    assert_eq!(
        RespuestaExterna::parsear("RECHAZADO"),
        RespuestaExterna::Rechazado
    );
    assert_eq!(
        RespuestaExterna::parsear("FINISHED"),
        RespuestaExterna::Finished
    );
    assert_eq!(
        RespuestaExterna::parsear("ERR NO_DISPONIBLE"),
        RespuestaExterna::NoDisponible
    );
    assert_eq!(
        RespuestaExterna::parsear("ERR MONTO_INVALIDO"),
        RespuestaExterna::Otra("ERR MONTO_INVALIDO".to_string())
    );
    assert_eq!(
        RespuestaExterna::parsear("OK"),
        RespuestaExterna::Otra("OK".to_string())
    );
}

#[test]
fn las_respuestas_se_muestran_como_las_manda_el_servicio() {
    for linea in ["READY", "RECHAZADO", "FINISHED", "ERR NO_DISPONIBLE"] {
        assert_eq!(RespuestaExterna::parsear(linea).to_string(), linea);
    }
}

#[test]
fn solo_la_indisponibilidad_se_reintenta() {
    assert!(RespuestaExterna::NoDisponible.es_transitoria());
    assert!(!RespuestaExterna::Rechazado.es_transitoria());
    assert!(!RespuestaExterna::Ready.es_transitoria());
    assert!(!RespuestaExterna::Finished.es_transitoria());
    assert!(!RespuestaExterna::Otra("ERR X".to_string()).es_transitoria());
}

#[test]
fn cada_asiento_de_la_reserva_tiene_su_entrada() {
    let reserva = Reserva {
        evento: 7,
        duracion_ms: 1_000,
        asientos: vec![AsientoId::nuevo(0, 2, 5), AsientoId::nuevo(0, 2, 6)],
        estado: EstadoReserva::Preparando,
        pago: Some(Pago {
            operacion_id: "op-1".to_string(),
            email: "ana@mail.com".to_string(),
            monto: 1_000,
        }),
        falta_terminar: false,
    };
    assert_eq!(reserva.entradas(18), vec!["18-0-2-5", "18-0-2-6"]);
}
