//! Tests del control de la entrada anterior: una réplica acepta lo que manda el líder solo si su
//! log coincide hasta ahí, descarta lo que tiene de más y nunca descarta algo confirmado; y el
//! líder, con las respuestas, encuentra desde dónde mandarle.

use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::comando::Comando;
use nodo::entrada_log::EntradaLog;
use nodo::estado_replicado::EstadoReplicado;
use nodo::linea_log::LineaLog;
use nodo::log_nodo::LogNodo;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::operacion::Operacion;
use nodo::progreso_replica::ProgresoReplica;
use nodo::recepcion::Recepcion;
use nodo::respuesta_nodo::RespuestaNodo;

/// Estado inicial con un evento de una fila de veinte asientos.
fn estado() -> EstadoReplicado {
    EstadoReplicado::nuevo(vec![Evento::nuevo(7, "Prueba", vec![Zona::nueva(1, 20)])])
}

/// `RESERVAR` del asiento `numero` con id de reserva `seq`.
fn reservar(seq: u64, numero: u16) -> Operacion {
    Operacion::Reservar {
        id_pedido: format!("p-{seq}"),
        evento: 7,
        reserva: seq,
        duracion_ms: 1_000,
        asientos: vec![AsientoId::nuevo(0, 0, numero)],
    }
}

/// Log con las entradas 1 a `cantidad`, todas de la época `epoca`, sin confirmar.
fn log_con(cantidad: u64, epoca: u64) -> LogNodo {
    let mut log = LogNodo::nuevo(estado());
    for seq in 1..=cantidad {
        log.agregar(epoca, reservar(seq, seq as u16));
    }
    log
}

/// Las entradas del log como `(seq, época)`.
fn resumen(log: &LogNodo) -> Vec<(u64, u64)> {
    log.desde(1, usize::MAX)
        .iter()
        .map(|entrada| (entrada.seq, entrada.epoca))
        .collect()
}

/// Lo que la réplica le contesta al líder según cómo recibió el mensaje.
fn contestar(recepcion: &Recepcion) -> RespuestaNodo {
    match recepcion {
        Recepcion::Aceptado { hasta, .. } => RespuestaNodo::Ok(*hasta),
        Recepcion::Falta(seq) => RespuestaNodo::Falta(*seq),
        Recepcion::NoCoincide => RespuestaNodo::NoCoincide,
        Recepcion::Conflicto(seq) => panic!("la réplica tendría que descartar la seq {seq}"),
    }
}

/// El líder le manda a la réplica lo que le falta, de a `lote` entradas, hasta que los dos logs
/// coinciden. Devuelve las respuestas de la réplica, en orden.
fn poner_al_dia(lider: &LogNodo, replica: &mut LogNodo, lote: usize) -> Vec<RespuestaNodo> {
    let mut progreso = ProgresoReplica::nuevo(lider.ultima_seq(), 0);
    let mut respuestas = Vec::new();
    while progreso.coincide() < lider.ultima_seq() {
        assert!(
            respuestas.len() < 100,
            "el líder no encontró dónde coinciden"
        );
        let seq_anterior = progreso.proxima() - 1;
        let entradas: Vec<(u64, Operacion)> = lider
            .desde(progreso.proxima(), lote)
            .iter()
            .map(|entrada| (entrada.epoca, entrada.operacion.clone()))
            .collect();
        let epoca_anterior = lider.epoca_de(seq_anterior).unwrap();
        let recepcion = replica.recibir(seq_anterior, epoca_anterior, &entradas);
        let respuesta = contestar(&recepcion);
        progreso.registrar(seq_anterior, respuesta);
        respuestas.push(respuesta);
    }
    respuestas
}

#[test]
fn el_latido_va_y_vuelve_igual() {
    let mensaje = MensajeNodo::Replicar {
        id: 1,
        epoca: 3,
        seq_anterior: 5,
        epoca_anterior: 3,
        confirmado: 5,
        entradas: Vec::new(),
    };
    assert_eq!(mensaje.to_string(), "REPLICAR 1 3 5 3 5 0");
    assert_eq!(MensajeNodo::parsear("REPLICAR 1 3 5 3 5 0"), Ok(mensaje));
}

#[test]
fn una_escritura_viaja_con_la_epoca_de_la_entrada() {
    let mensaje = MensajeNodo::Replicar {
        id: 1,
        epoca: 3,
        seq_anterior: 4,
        epoca_anterior: 3,
        confirmado: 4,
        entradas: vec![(3, reservar(5, 4))],
    };
    let linea = "REPLICAR 1 3 4 3 4 1 3 RESERVAR p-5 7 5 1000 0-0-4";
    assert_eq!(mensaje.to_string(), linea);
    assert_eq!(MensajeNodo::parsear(linea), Ok(mensaje));
}

#[test]
fn la_puesta_al_dia_lleva_varias_entradas_separadas() {
    // un líder de la época 11 manda una entrada que creó el líder de la época 3 y una suya
    let mensaje = MensajeNodo::Replicar {
        id: 3,
        epoca: 11,
        seq_anterior: 5,
        epoca_anterior: 3,
        confirmado: 5,
        entradas: vec![
            (3, reservar(6, 5)),
            (
                11,
                Operacion::Liberar {
                    reserva: 2,
                    motivo: nodo::motivo_liberacion::MotivoLiberacion::Vencio,
                },
            ),
        ],
    };
    let linea = "REPLICAR 3 11 5 3 5 2 3 RESERVAR p-6 7 6 1000 0-0-5 | 11 LIBERAR 2 VENCIO";
    assert_eq!(mensaje.to_string(), linea);
    assert_eq!(MensajeNodo::parsear(linea), Ok(mensaje));
}

#[test]
fn un_replicar_mal_formado_se_rechaza() {
    // anuncia dos entradas y trae una
    assert!(MensajeNodo::parsear("REPLICAR 1 3 4 3 4 2 3 RESERVAR p-5 7 5 1000 0-0-4").is_err());
    // anuncia ninguna y trae una
    assert!(MensajeNodo::parsear("REPLICAR 1 3 4 3 4 0 3 RESERVAR p-5 7 5 1000 0-0-4").is_err());
    // la entrada no trae su época
    assert!(MensajeNodo::parsear("REPLICAR 1 3 4 3 4 1 RESERVAR p-5 7 5 1000 0-0-4").is_err());
    // faltan campos
    assert!(MensajeNodo::parsear("REPLICAR 1 3 4 3").is_err());
    assert!(MensajeNodo::parsear("LATIDO 1 3 4 1").is_err());
}

#[test]
fn un_campo_del_cliente_no_puede_traer_el_separador_de_entradas() {
    assert!(Comando::parsear("COMPRAR 1 op|1 ana@mail.com 100").is_err());
    assert!(Comando::parsear("COMPRAR 1 op-1 ana|b@mail.com 100").is_err());
    assert!(Comando::parsear("COMPRAR 1 op-1 ana@mail.com 100").is_ok());
}

#[test]
fn las_respuestas_entre_nodos_van_y_vuelven_igual() {
    for (respuesta, linea) in [
        (RespuestaNodo::Ok(5), "OK 5"),
        (RespuestaNodo::Falta(3), "FALTA 3"),
        (RespuestaNodo::NoCoincide, "NO_COINCIDE"),
        (
            RespuestaNodo::EpocaVieja {
                epoca: 11,
                coordinador: Some(3),
            },
            "EPOCA_VIEJA 11 3",
        ),
        (
            RespuestaNodo::EpocaVieja {
                epoca: 11,
                coordinador: None,
            },
            "EPOCA_VIEJA 11 ?",
        ),
    ] {
        assert_eq!(respuesta.to_string(), linea);
        assert_eq!(RespuestaNodo::parsear(linea), Ok(respuesta));
    }
    assert!(RespuestaNodo::parsear("OK").is_err());
    assert!(RespuestaNodo::parsear("FALTA tres").is_err());
    assert!(RespuestaNodo::parsear("QUIZAS").is_err());
    assert!(RespuestaNodo::parsear("EPOCA_VIEJA 11").is_err());
    assert!(RespuestaNodo::parsear("EPOCA_VIEJA 11 tres").is_err());
}

#[test]
fn si_la_anterior_coincide_anota_la_entrada_y_no_la_aplica() {
    let mut replica = log_con(4, 3);

    let recepcion = replica.recibir(4, 3, &[(3, reservar(5, 5))]);

    let anotada = LineaLog::Entrada(EntradaLog {
        seq: 5,
        epoca: 3,
        operacion: reservar(5, 5),
    });
    assert_eq!(
        recepcion,
        Recepcion::Aceptado {
            hasta: 5,
            lineas: vec![anotada]
        }
    );
    assert_eq!(replica.ultima_seq(), 5);
    assert_eq!(replica.confirmado(), 0);
    assert!(replica.replicado().reserva(5).is_none());
}

#[test]
fn sin_la_entrada_anterior_contesta_desde_donde_le_falta() {
    let mut replica = log_con(2, 3);

    assert_eq!(
        replica.recibir(4, 3, &[(3, reservar(5, 5))]),
        Recepcion::Falta(3)
    );
    assert_eq!(replica.ultima_seq(), 2);
}

#[test]
fn con_la_anterior_de_otra_epoca_no_acepta_nada() {
    let mut replica = log_con(4, 3);

    // el líder dice que su seq 4 es de la época 7; la de la réplica es de la 3
    assert_eq!(
        replica.recibir(4, 7, &[(7, reservar(5, 5))]),
        Recepcion::NoCoincide
    );
    assert_eq!(resumen(&replica), vec![(1, 3), (2, 3), (3, 3), (4, 3)]);
}

#[test]
fn un_latido_solo_verifica_la_entrada_anterior() {
    let mut replica = log_con(4, 3);

    assert_eq!(
        replica.recibir(4, 3, &[]),
        Recepcion::Aceptado {
            hasta: 4,
            lineas: Vec::new()
        }
    );
    assert_eq!(replica.recibir(5, 3, &[]), Recepcion::Falta(5));
    assert_eq!(replica.recibir(4, 7, &[]), Recepcion::NoCoincide);
}

#[test]
fn el_log_vacio_acepta_desde_la_primera_entrada() {
    let mut replica = LogNodo::nuevo(estado());

    let recepcion = replica.recibir(0, 0, &[(3, reservar(1, 1))]);

    assert!(matches!(recepcion, Recepcion::Aceptado { hasta: 1, .. }));
    assert_eq!(resumen(&replica), vec![(1, 3)]);
}

#[test]
fn una_entrada_que_ya_tiene_igual_no_se_anota_de_nuevo() {
    let mut replica = log_con(5, 3);

    // el líder reenvía la 5 porque no le llegó la confirmación
    let recepcion = replica.recibir(4, 3, &[(3, reservar(5, 5))]);

    assert_eq!(
        recepcion,
        Recepcion::Aceptado {
            hasta: 5,
            lineas: Vec::new()
        }
    );
    assert_eq!(replica.ultima_seq(), 5);
}

#[test]
fn si_en_esa_secuencia_tenia_otra_cosa_la_descarta_con_todo_lo_que_sigue() {
    // la réplica tiene la 4 y la 5 de un líder que cayó antes de confirmarlas
    let mut replica = log_con(5, 3);
    replica.confirmar_hasta(3).unwrap();

    let recepcion = replica.recibir(3, 3, &[(7, reservar(4, 10))]);

    assert!(matches!(recepcion, Recepcion::Aceptado { hasta: 4, .. }));
    assert_eq!(resumen(&replica), vec![(1, 3), (2, 3), (3, 3), (4, 7)]);
    assert_eq!(replica.entrada(4).unwrap().operacion, reservar(4, 10));
    // nada de lo descartado estaba aplicado: no hubo nada que deshacer
    assert_eq!(replica.confirmado(), 3);
    assert!(replica.replicado().reserva(4).is_none());
}

#[test]
fn nunca_descarta_una_entrada_confirmada() {
    let mut replica = log_con(4, 3);
    replica.confirmar_hasta(4).unwrap();

    // un mensaje que obligaría a cambiar la 4, ya confirmada
    assert_eq!(
        replica.recibir(3, 3, &[(7, reservar(4, 10))]),
        Recepcion::Conflicto(4)
    );
    // o que dice que la anterior, ya confirmada, es de otra época
    assert_eq!(replica.recibir(4, 7, &[]), Recepcion::Conflicto(4));
    assert_eq!(resumen(&replica), vec![(1, 3), (2, 3), (3, 3), (4, 3)]);
}

#[test]
fn lo_descartado_tampoco_vuelve_al_reiniciar() {
    let mut replica = LogNodo::nuevo(estado());
    let mut disco = vec![
        replica.agregar(3, reservar(1, 1)),
        replica.agregar(3, reservar(2, 2)),
        replica.agregar(3, reservar(3, 3)),
    ];
    disco.extend(replica.confirmar_hasta(1).unwrap());
    // el líder nuevo le cambia la 2: en el archivo queda como una entrada más, al final
    match replica.recibir(1, 3, &[(7, reservar(2, 10))]) {
        Recepcion::Aceptado { lineas, .. } => disco.extend(lineas),
        otra => panic!("no la aceptó: {otra:?}"),
    }
    disco.extend(replica.confirmar_hasta(2).unwrap());

    let recuperado = LogNodo::recuperar(estado(), &disco).unwrap();

    assert_eq!(resumen(&recuperado), vec![(1, 3), (2, 7)]);
    assert_eq!(recuperado.confirmado(), 2);
    assert_eq!(recuperado.entrada(2).unwrap().operacion, reservar(2, 10));
}

#[test]
fn un_archivo_que_reemplaza_una_entrada_confirmada_no_se_recupera() {
    let lineas = [
        LineaLog::Entrada(EntradaLog {
            seq: 1,
            epoca: 3,
            operacion: reservar(1, 1),
        }),
        LineaLog::Commit(1),
        LineaLog::Entrada(EntradaLog {
            seq: 1,
            epoca: 7,
            operacion: reservar(1, 2),
        }),
    ];
    assert!(LogNodo::recuperar(estado(), &lineas).is_err());
}

#[test]
fn una_replica_atrasada_pide_desde_donde_le_falta_y_queda_igual() {
    let lider = log_con(9, 3);
    let mut replica = log_con(2, 3);

    let respuestas = poner_al_dia(&lider, &mut replica, 3);

    // el primer mensaje supone que está al día: contesta que le falta desde la 3
    assert_eq!(
        respuestas,
        vec![
            RespuestaNodo::Falta(3),
            RespuestaNodo::Ok(5),
            RespuestaNodo::Ok(8),
            RespuestaNodo::Ok(9)
        ]
    );
    assert_eq!(resumen(&replica), resumen(&lider));
}

#[test]
fn un_nodo_que_vuelve_con_una_entrada_sin_confirmar_queda_igual_que_el_lider() {
    // El nodo 1 era líder en la época 3: anotó la seq 2 y se cayó antes de mandarla. Mientras
    // tanto el nodo 3 asumió con la época 11 y escribió y confirmó su propia seq 2.
    let mut lider = log_con(1, 3);
    lider.agregar(11, reservar(2, 10));
    lider.confirmar_hasta(2).unwrap();
    let mut vuelve = log_con(1, 3);
    vuelve.agregar(3, reservar(2, 5));
    vuelve.confirmar_hasta(1).unwrap();

    let respuestas = poner_al_dia(&lider, &mut vuelve, 10);

    // al latido contesta que no coincide; el líder retrocede una entrada y ahí sí
    assert_eq!(
        respuestas,
        vec![RespuestaNodo::NoCoincide, RespuestaNodo::Ok(2)]
    );
    assert_eq!(resumen(&vuelve), vec![(1, 3), (2, 11)]);
    // con el aviso de commit aplica la del líder; la suya nunca estuvo aplicada
    vuelve.confirmar_hasta(lider.confirmado()).unwrap();
    assert_eq!(vuelve.entrada(2), lider.entrada(2));
    assert!(vuelve.replicado().reserva(2).is_some());
    assert_eq!(vuelve.replicado().reserva(2), lider.replicado().reserva(2));
}

#[test]
fn si_hay_varias_entradas_de_mas_el_lider_retrocede_de_a_una() {
    // la réplica tiene tres entradas de la época 3 que el líder de la época 7 no tiene
    let mut lider = log_con(2, 3);
    for seq in 3..=5 {
        lider.agregar(7, reservar(seq, 10 + seq as u16));
    }
    let mut replica = log_con(5, 3);

    let respuestas = poner_al_dia(&lider, &mut replica, 10);

    assert_eq!(
        respuestas,
        vec![
            RespuestaNodo::NoCoincide,
            RespuestaNodo::NoCoincide,
            RespuestaNodo::NoCoincide,
            RespuestaNodo::Ok(5)
        ]
    );
    assert_eq!(resumen(&replica), resumen(&lider));
}

#[test]
fn el_progreso_de_una_replica_sigue_sus_respuestas() {
    let mut progreso = ProgresoReplica::nuevo(8, 0);
    assert_eq!((progreso.proxima(), progreso.coincide()), (9, 0));

    progreso.registrar(8, RespuestaNodo::NoCoincide);
    assert_eq!((progreso.proxima(), progreso.coincide()), (8, 0));

    progreso.registrar(7, RespuestaNodo::Falta(4));
    assert_eq!((progreso.proxima(), progreso.coincide()), (4, 0));

    progreso.registrar(3, RespuestaNodo::Ok(8));
    assert_eq!((progreso.proxima(), progreso.coincide()), (9, 8));

    // una respuesta vieja no hace retroceder lo que ya se sabe que coincide
    progreso.registrar(3, RespuestaNodo::Ok(5));
    assert_eq!((progreso.proxima(), progreso.coincide()), (9, 8));

    // pero si la réplica dice que le falta, vale lo que dice ella
    progreso.registrar(8, RespuestaNodo::Falta(6));
    assert_eq!((progreso.proxima(), progreso.coincide()), (6, 5));
}
