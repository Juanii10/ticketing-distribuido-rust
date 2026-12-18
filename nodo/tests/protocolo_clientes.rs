//! Tests del protocolo de clientes: cada comando y cada respuesta vuelve igual después de
//! escribirse y parsearse.

use inventario::asiento_id::AsientoId;
use nodo::comando::Comando;
use nodo::estado_reserva::EstadoReserva;
use nodo::estrategia_sincronizacion::EstrategiaSincronizacion;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::respuesta::Respuesta;
use nodo::resumen_evento::ResumenEvento;

#[test]
fn los_comandos_van_y_vuelven_igual() {
    let comandos = [
        Comando::Ping,
        Comando::Eventos,
        Comando::Asientos { evento: 2 },
        Comando::Reservar {
            id_pedido: "ped-7".to_string(),
            evento: 1,
            cantidad: 3,
        },
        Comando::Comprar {
            reserva: 18,
            operacion_id: "op-abc".to_string(),
            email: "ana@mail.com".to_string(),
            monto: 150_000,
        },
        Comando::Cancelar { reserva: 18 },
        Comando::Estado { reserva: 18 },
    ];
    for comando in comandos {
        assert_eq!(Comando::parsear(&comando.to_string()), Ok(comando));
    }
}

#[test]
fn solo_reservar_comprar_y_cancelar_son_escrituras() {
    assert!(
        Comando::parsear("RESERVAR ped-7 1 2")
            .unwrap()
            .es_escritura()
    );
    assert!(
        Comando::parsear("COMPRAR 1 op a@b.c 10")
            .unwrap()
            .es_escritura()
    );
    assert!(Comando::parsear("CANCELAR 1").unwrap().es_escritura());
    assert!(!Comando::parsear("EVENTOS").unwrap().es_escritura());
    assert!(!Comando::parsear("ASIENTOS 1").unwrap().es_escritura());
    assert!(!Comando::parsear("ESTADO 1").unwrap().es_escritura());
}

#[test]
fn los_comandos_mal_formados_se_rechazan() {
    assert!(Comando::parsear("RESERVAR ped-7 1").is_err());
    assert!(Comando::parsear("RESERVAR ped-7 uno 2").is_err());
    // sin id de pedido, o con un id que rompería la línea del log
    assert!(Comando::parsear("RESERVAR 1 2").is_err());
    assert!(Comando::parsear("RESERVAR ped|7 1 2").is_err());
    assert!(Comando::parsear("COMPRAR 1 op a@b.c").is_err());
    assert!(Comando::parsear("VENDER 1").is_err());
    assert!(Comando::parsear("").is_err());
}

#[test]
fn las_respuestas_a_clientes_van_y_vuelven_igual() {
    let respuestas = [
        Respuesta::Eventos(vec![
            ResumenEvento {
                id: 1,
                nombre: "River-Boca".to_string(),
                libres: 350,
            },
            ResumenEvento {
                id: 2,
                nombre: "Final".to_string(),
                libres: 0,
            },
        ]),
        Respuesta::Eventos(vec![]),
        Respuesta::Asientos(vec![AsientoId::nuevo(0, 0, 4), AsientoId::nuevo(1, 2, 0)]),
        Respuesta::Asientos(vec![]),
        Respuesta::Reserva {
            id: 18,
            duracion_ms: 300_000,
            estado: EstadoReserva::Reservada,
            asientos: vec![AsientoId::nuevo(0, 2, 5), AsientoId::nuevo(0, 2, 6)],
        },
        Respuesta::Reserva {
            id: 19,
            duracion_ms: 5,
            estado: EstadoReserva::Cancelada(MotivoLiberacion::Vencio),
            asientos: vec![AsientoId::nuevo(0, 0, 0)],
        },
        Respuesta::Reserva {
            id: 20,
            duracion_ms: 300_000,
            estado: EstadoReserva::Preparando,
            asientos: vec![AsientoId::nuevo(0, 0, 1)],
        },
        Respuesta::Reserva {
            id: 21,
            duracion_ms: 300_000,
            estado: EstadoReserva::Confirmada,
            asientos: vec![AsientoId::nuevo(0, 0, 2)],
        },
        Respuesta::Reserva {
            id: 22,
            duracion_ms: 300_000,
            estado: EstadoReserva::Terminada,
            asientos: vec![AsientoId::nuevo(0, 0, 3)],
        },
        Respuesta::Reserva {
            id: 23,
            duracion_ms: 300_000,
            estado: EstadoReserva::Cancelada(MotivoLiberacion::Rechazado),
            asientos: vec![AsientoId::nuevo(0, 0, 4)],
        },
        Respuesta::Rechazado("reserva 3 en estado PREPARANDO".to_string()),
        Respuesta::SinQuorum,
    ];
    for respuesta in respuestas {
        assert_eq!(Respuesta::parsear(&respuesta.to_string()), Ok(respuesta));
    }
}

#[test]
fn una_reserva_se_escribe_legible_para_el_cliente() {
    let respuesta = Respuesta::Reserva {
        id: 18,
        duracion_ms: 1000,
        estado: EstadoReserva::Cancelada(MotivoLiberacion::Rechazado),
        asientos: vec![AsientoId::nuevo(0, 2, 5)],
    };
    assert_eq!(
        respuesta.to_string(),
        "OK RESERVA 18 1000 CANCELADA RECHAZADO 0-2-5"
    );
    assert_eq!(
        Respuesta::Eventos(vec![ResumenEvento {
            id: 1,
            nombre: "River-Boca".to_string(),
            libres: 350
        }])
        .to_string(),
        "OK EVENTOS 1 1 River-Boca 350"
    );
}

#[test]
fn una_respuesta_con_la_cantidad_mal_no_se_acepta() {
    assert!(Respuesta::parsear("OK EVENTOS 2 1 River-Boca 350").is_err());
    assert!(Respuesta::parsear("OK ASIENTOS 2 0-0-1").is_err());
    // las respuestas que se dan los nodos entre sí no son respuestas a un cliente
    assert!(Respuesta::parsear("OK 18").is_err());
    assert!(Respuesta::parsear("ERR EPOCA_VIEJA 4 3").is_err());
}

#[test]
fn la_estrategia_de_sincronizacion_se_lee_del_flag() {
    assert_eq!(
        EstrategiaSincronizacion::parsear("uno"),
        Ok(EstrategiaSincronizacion::UnoPorUno)
    );
    assert_eq!(
        EstrategiaSincronizacion::parsear("lote"),
        Ok(EstrategiaSincronizacion::Lote(100))
    );
    assert_eq!(
        EstrategiaSincronizacion::parsear("lote:25"),
        Ok(EstrategiaSincronizacion::Lote(25))
    );
    assert!(EstrategiaSincronizacion::parsear("lote:0").is_err());
    assert!(EstrategiaSincronizacion::parsear("snapshot").is_err());
    assert_eq!(EstrategiaSincronizacion::Lote(25).to_string(), "lote:25");
}
