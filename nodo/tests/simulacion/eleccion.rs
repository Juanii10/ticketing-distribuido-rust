//! Elección de coordinador: el Bully con la prioridad dada por el log, y lo que pasa con las
//! épocas cuando cambia el líder.

use crate::ayudas::{ELECCION, en, estado_de, nodo_suelto, reserva_de, reservar};
use crate::cluster_simulado::{ClusterSimulado, EVENTO, UMBRAL};
use nodo::accion::Accion;
use nodo::comando::Comando;
use nodo::estado_reserva::EstadoReserva;
use nodo::evento_nodo::EventoNodo;
use nodo::linea_log::LineaLog;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::respuesta::Respuesta;
use nodo::respuesta_nodo::RespuestaNodo;
use nodo::rol::Rol;

#[test]
fn los_mensajes_de_la_eleccion_van_y_vuelven_como_texto() {
    let election = MensajeNodo::Election {
        id: 2,
        epoca: 13,
        epoca_ultima: 7,
        seq_ultima: 42,
    };
    assert_eq!(election.to_string(), "ELECTION 2 13 7 42");
    assert_eq!(MensajeNodo::parsear("ELECTION 2 13 7 42"), Ok(election));

    let coordinator = MensajeNodo::Coordinator { id: 2, epoca: 13 };
    assert_eq!(coordinator.to_string(), "COORDINATOR 2 13");
    assert_eq!(MensajeNodo::parsear("COORDINATOR 2 13"), Ok(coordinator));

    for (texto, respuesta) in [
        ("ACEPTO 13", RespuestaNodo::Acepto(13)),
        ("OK 13", RespuestaNodo::Ok(13)),
        (
            "EPOCA_VIEJA 13 2",
            RespuestaNodo::EpocaVieja {
                epoca: 13,
                coordinador: Some(2),
            },
        ),
        (
            "EPOCA_VIEJA 13 ?",
            RespuestaNodo::EpocaVieja {
                epoca: 13,
                coordinador: None,
            },
        ),
    ] {
        assert_eq!(respuesta.to_string(), texto);
        assert_eq!(RespuestaNodo::parsear(texto), Ok(respuesta));
    }
    assert!(MensajeNodo::parsear("ELECTION 2 13 7").is_err());
    assert!(MensajeNodo::parsear("COORDINATOR dos 13").is_err());
}

#[test]
fn ante_un_election_de_mas_prioridad_anota_la_epoca_y_recien_despues_acepta() {
    let mut nodo = nodo_suelto(1);
    let acciones = nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Election {
            id: 3,
            epoca: 5,
            epoca_ultima: 0,
            seq_ultima: 0,
        }),
    );
    assert_eq!(
        acciones,
        vec![
            Accion::Anotar {
                lineas: vec![LineaLog::Epoca(5)],
                esperar_disco: true,
            },
            Accion::ContestarNodo(RespuestaNodo::Acepto(5)),
        ]
    );
    assert_eq!(nodo.log().epoca(), 5);
    assert!(matches!(nodo.rol(), Rol::EsperandoCoordinador { .. }));
    assert_eq!(nodo.coordinador(), None);
}

#[test]
fn ante_un_election_de_menos_prioridad_contesta_ok_y_se_postula_con_una_epoca_mayor() {
    let mut nodo = nodo_suelto(3);
    let acciones = nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Election {
            id: 1,
            epoca: 3,
            epoca_ultima: 0,
            seq_ultima: 0,
        }),
    );
    // con tres nodos, la época que sigue a la 3 para el nodo de la tercera posición es la 8
    let propia = MensajeNodo::Election {
        id: 3,
        epoca: 8,
        epoca_ultima: 0,
        seq_ultima: 0,
    };
    assert_eq!(
        acciones[..3],
        [
            Accion::Anotar {
                lineas: vec![LineaLog::Epoca(3)],
                esperar_disco: true,
            },
            Accion::ContestarNodo(RespuestaNodo::Ok(3)),
            Accion::Anotar {
                lineas: vec![LineaLog::Epoca(8)],
                esperar_disco: true,
            },
        ]
    );
    for a in [1, 2] {
        assert!(acciones.contains(&Accion::Enviar {
            a,
            mensaje: propia.clone(),
        }));
    }
    assert!(matches!(nodo.rol(), Rol::Candidato { .. }));
}

#[test]
fn la_prioridad_mira_primero_el_log_y_recien_despues_el_id() {
    // el nodo 3 tiene el log vacío: aunque su id sea el mayor, acepta al nodo 1, que tiene una
    // entrada
    let mut nodo = nodo_suelto(3);
    let acciones = nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Election {
            id: 1,
            epoca: 6,
            epoca_ultima: 5,
            seq_ultima: 1,
        }),
    );
    assert!(acciones.contains(&Accion::ContestarNodo(RespuestaNodo::Acepto(6))));

    // y entre dos logs, pesa más la época de la última entrada que el largo: el nodo 2 tiene tres
    // entradas de la época 5 y no acepta a uno que tiene diez de la época 4
    let mut nodo = nodo_suelto(2);
    nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Replicar {
            id: 3,
            epoca: 5,
            seq_anterior: 0,
            epoca_anterior: 0,
            confirmado: 0,
            entradas: vec![
                (5, reservar(1, 1)),
                (5, reservar(2, 2)),
                (5, reservar(3, 3)),
            ],
        }),
    );
    let acciones = nodo.manejar(
        en(20),
        EventoNodo::Mensaje(MensajeNodo::Election {
            id: 1,
            epoca: 6,
            epoca_ultima: 4,
            seq_ultima: 10,
        }),
    );
    assert!(acciones.contains(&Accion::ContestarNodo(RespuestaNodo::Ok(6))));
}

#[test]
fn con_la_mayoria_no_alcanza_el_candidato_espera_la_respuesta_de_todos() {
    // el nodo 1 se postula, y el 2 lo acepta: ya son dos de tres
    let mut nodo = nodo_suelto(1);
    let acciones = nodo.manejar(en(UMBRAL), EventoNodo::Tic);
    let election = MensajeNodo::Election {
        id: 1,
        epoca: 3,
        epoca_ultima: 0,
        seq_ultima: 0,
    };
    assert!(acciones.contains(&Accion::Enviar {
        a: 3,
        mensaje: election.clone(),
    }));
    let acciones = nodo.manejar(
        en(UMBRAL + 10),
        EventoNodo::Respuesta {
            de: 2,
            mensaje: election.clone(),
            respuesta: Some(RespuestaNodo::Acepto(3)),
        },
    );
    assert_eq!(acciones, []);
    assert!(matches!(nodo.rol(), Rol::Candidato { .. }));

    // el 3 tiene más prioridad y contesta OK: el nodo 1 se retira sin haber asumido
    let acciones = nodo.manejar(
        en(UMBRAL + 20),
        EventoNodo::Respuesta {
            de: 3,
            mensaje: election,
            respuesta: Some(RespuestaNodo::Ok(3)),
        },
    );
    assert_eq!(acciones, []);
    assert!(matches!(nodo.rol(), Rol::EsperandoCoordinador { .. }));
    assert_eq!(nodo.log().ultima_seq(), 0);
}

#[test]
fn si_alguien_no_contesta_el_candidato_asume_cuando_se_sabe_o_vence_la_espera() {
    let election = MensajeNodo::Election {
        id: 3,
        epoca: 5,
        epoca_ultima: 0,
        seq_ultima: 0,
    };
    let acepta = |de| EventoNodo::Respuesta {
        de,
        mensaje: election.clone(),
        respuesta: Some(RespuestaNodo::Acepto(5)),
    };

    // el nodo 2 está caído: la conexión falla enseguida, y con eso ya contestaron todos
    let mut nodo = nodo_suelto(3);
    nodo.manejar(en(UMBRAL), EventoNodo::Tic);
    nodo.manejar(en(UMBRAL + 10), acepta(1));
    assert!(!nodo.es_lider());
    nodo.manejar(
        en(UMBRAL + 20),
        EventoNodo::Respuesta {
            de: 2,
            mensaje: election.clone(),
            respuesta: None,
        },
    );
    assert!(nodo.es_lider());

    // el nodo 2 no contesta ni se sabe nada de él: asume cuando vence la espera, un umbral
    // después de postularse
    let mut nodo = nodo_suelto(3);
    nodo.manejar(en(UMBRAL), EventoNodo::Tic);
    nodo.manejar(en(UMBRAL + 10), acepta(1));
    nodo.manejar(en(2 * UMBRAL - 10), EventoNodo::Tic);
    assert!(!nodo.es_lider());
    nodo.manejar(en(2 * UMBRAL), EventoNodo::Tic);
    assert!(nodo.es_lider());

    // y si en ese tiempo no lo aceptó una mayoría, no asume
    let mut nodo = nodo_suelto(3);
    nodo.manejar(en(UMBRAL), EventoNodo::Tic);
    nodo.manejar(en(2 * UMBRAL), EventoNodo::Tic);
    assert!(matches!(nodo.rol(), Rol::EsperandoCoordinador { .. }));
}

#[test]
fn un_mensaje_de_una_epoca_anterior_recibe_epoca_vieja_y_no_cambia_nada() {
    let mut nodo = nodo_suelto(1);
    nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Coordinator { id: 3, epoca: 5 }),
    );
    assert_eq!(nodo.coordinador(), Some(3));
    let acciones = nodo.manejar(
        en(20),
        EventoNodo::Mensaje(MensajeNodo::Replicar {
            id: 2,
            epoca: 4,
            seq_anterior: 0,
            epoca_anterior: 0,
            confirmado: 0,
            entradas: vec![(4, reservar(1, 1))],
        }),
    );
    assert_eq!(
        acciones,
        vec![Accion::ContestarNodo(RespuestaNodo::EpocaVieja {
            epoca: 5,
            coordinador: Some(3),
        })]
    );
    assert_eq!(nodo.log().ultima_seq(), 0);
    assert_eq!(nodo.coordinador(), Some(3));
}

#[test]
fn si_le_piden_descartar_algo_confirmado_el_nodo_se_detiene() {
    let mut nodo = nodo_suelto(1);
    // el líder de la época 5 le manda la seq 1 y después le avisa que está confirmada
    nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Replicar {
            id: 3,
            epoca: 5,
            seq_anterior: 0,
            epoca_anterior: 0,
            confirmado: 0,
            entradas: vec![(5, reservar(1, 1))],
        }),
    );
    nodo.manejar(
        en(20),
        EventoNodo::Mensaje(MensajeNodo::Replicar {
            id: 3,
            epoca: 5,
            seq_anterior: 1,
            epoca_anterior: 5,
            confirmado: 1,
            entradas: vec![],
        }),
    );
    assert_eq!(nodo.log().confirmado(), 1);
    // si el protocolo se cumple esto no pasa: un líder de otra época con otra entrada en la seq 1
    let acciones = nodo.manejar(
        en(30),
        EventoNodo::Mensaje(MensajeNodo::Replicar {
            id: 2,
            epoca: 7,
            seq_anterior: 0,
            epoca_anterior: 0,
            confirmado: 0,
            entradas: vec![(7, reservar(1, 2))],
        }),
    );
    assert!(acciones.iter().any(|a| matches!(a, Accion::Detener(_))));
    assert!(
        !acciones
            .iter()
            .any(|a| matches!(a, Accion::ContestarNodo(_)))
    );
    assert_eq!(nodo.log().epoca_de(1), Some(5));
}

#[test]
fn al_arrancar_asume_el_de_mayor_id_y_los_demas_lo_siguen() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(3));
    let epoca = cluster.nodo(3).log().epoca();
    assert!(epoca > 0);
    for id in [1, 2] {
        assert!(matches!(cluster.nodo(id).rol(), Rol::Replica { .. }));
        assert_eq!(cluster.nodo(id).coordinador(), Some(3));
        assert_eq!(cluster.nodo(id).log().epoca(), epoca);
    }
    // la época quedó anotada en el disco de los tres
    for id in 1..=3 {
        assert!(cluster.archivo(id).contains(&LineaLog::Epoca(epoca)));
    }
}

#[test]
fn el_cluster_puede_tener_cualquier_cantidad_de_nodos() {
    for cantidad in [1, 2, 4, 5, 7] {
        let mut cluster = ClusterSimulado::nuevo(cantidad);
        cluster.avanzar(ELECCION);
        assert_eq!(cluster.lider(), Some(cantidad), "con {cantidad} nodos");
        let comando = cluster.reservar(cantidad, 2);
        assert!(
            reserva_de(&cluster, comando).is_some(),
            "con {cantidad} nodos"
        );
    }
}

#[test]
fn si_cae_el_lider_asume_el_de_mayor_id_de_los_que_quedan_con_una_epoca_mayor() {
    let mut cluster = ClusterSimulado::nuevo(5);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(5));
    let epoca = cluster.nodo(5).log().epoca();

    cluster.matar(5);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(4));
    assert!(cluster.nodo(4).log().epoca() > epoca);
    assert!(cluster.hubo_aviso("el nodo 5 dejó de latir"));
    for id in 1..=3 {
        assert_eq!(cluster.nodo(id).coordinador(), Some(4));
    }
}

#[test]
fn con_logs_distintos_gana_el_mas_completo_aunque_tenga_menor_id() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    // el nodo 2 se pierde tres escrituras, que se confirman con los nodos 1 y 3
    cluster.matar(2);
    let reservas: Vec<u64> = (0..3)
        .map(|_| {
            let comando = cluster.reservar(3, 1);
            reserva_de(&cluster, comando).expect("con dos de tres nodos hay mayoría")
        })
        .collect();

    // cae el líder y vuelve el nodo 2 con el log vacío: quedan el 1, con todo, y el 2, sin nada
    cluster.matar(3);
    cluster.revivir(2);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(1));

    // el líder nuevo puso al día al nodo 2 y las tres reservas están en los dos
    assert_eq!(cluster.log(2), cluster.log(1));
    for reserva in reservas {
        for id in [1, 2] {
            assert_eq!(
                estado_de(&cluster, id, reserva),
                Some(EstadoReserva::Reservada)
            );
        }
    }
}

#[test]
fn sin_una_mayoria_de_nodos_vivos_nadie_asume() {
    let mut cluster = ClusterSimulado::nuevo(5);
    cluster.avanzar(ELECCION);
    let epoca = cluster.nodo(1).log().epoca();
    for id in [3, 4, 5] {
        cluster.matar(id);
    }
    cluster.avanzar(5 * ELECCION);

    // los dos que quedan se postulan una y otra vez, pero dos de cinco no son mayoría
    assert_eq!(cluster.lideres(), Vec::<u32>::new());
    assert!(cluster.nodo(2).log().epoca() > epoca);
    let comando = cluster.reservar(2, 1);
    assert_eq!(cluster.respuesta(comando), Some(&Respuesta::NoLider(None)));

    // con un tercero vuelve a haber mayoría
    cluster.revivir(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(3));
}

#[test]
fn lo_que_se_le_contesto_a_un_cliente_sobrevive_a_la_caida_del_lider() {
    let mut cluster = ClusterSimulado::nuevo(5);
    cluster.avanzar(ELECCION);
    let comando = cluster.reservar(5, 4);
    let reserva = reserva_de(&cluster, comando).expect("el líder contesta con la reserva");

    // el líder cae apenas contestó: todavía no les avisó a las réplicas que estaba confirmada
    cluster.matar(5);
    cluster.avanzar(ELECCION);
    let lider = cluster.lider().expect("quedan cuatro de cinco");
    let comando = cluster.comando(lider, Comando::Estado { reserva });
    assert!(matches!(
        cluster.respuesta(comando),
        Some(Respuesta::Reserva {
            estado: EstadoReserva::Reservada,
            asientos,
            ..
        }) if asientos.len() == 4
    ));
}

#[test]
fn una_replica_que_vuelve_atrasada_se_pone_al_dia_de_a_lotes() {
    let mut cluster = ClusterSimulado::con_lote(3, 2);
    cluster.avanzar(ELECCION);
    cluster.matar(1);
    for _ in 0..5 {
        let comando = cluster.reservar(3, 1);
        assert!(reserva_de(&cluster, comando).is_some());
    }
    cluster.revivir(1);
    cluster.avanzar(ELECCION);

    assert_eq!(cluster.lider(), Some(3));
    assert_eq!(cluster.log(1), cluster.log(3));
    assert_eq!(
        cluster.nodo(1).log().confirmado(),
        cluster.nodo(3).log().confirmado()
    );
    assert!(cluster.nodo(1).log().confirmado() >= 5);
}

#[test]
fn quien_no_es_lider_contesta_no_lider_con_la_direccion_del_coordinador() {
    let mut cluster = ClusterSimulado::nuevo(3);
    // antes de la primera elección nadie sabe a quién mandar al cliente
    let comando = cluster.comando(1, Comando::Eventos);
    assert_eq!(cluster.respuesta(comando), Some(&Respuesta::NoLider(None)));

    cluster.avanzar(ELECCION);
    for comando in [
        Comando::Eventos,
        Comando::Reservar {
            id_pedido: "p-1".to_string(),
            evento: EVENTO,
            cantidad: 1,
        },
    ] {
        let numero = cluster.comando(1, comando);
        assert_eq!(
            cluster.respuesta(numero),
            Some(&Respuesta::NoLider(Some("127.0.0.1:8003".to_string())))
        );
    }
}

#[test]
fn una_replica_que_estuvo_detenida_no_da_por_caido_al_lider() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    let epoca = cluster.nodo(3).log().epoca();

    cluster.pausar(1);
    cluster.avanzar(5 * UMBRAL);
    cluster.reanudar(1);
    cluster.avanzar(ELECCION);

    // al reanudarse pasó mucho más que el umbral desde el último latido que leyó, pero el líder
    // nunca dejó de latir: no hay elección
    assert_eq!(cluster.lider(), Some(3));
    assert_eq!(cluster.nodo(1).log().epoca(), epoca);
    assert!(cluster.hubo_aviso("nodo 1: estuve detenido"));
}

#[test]
fn un_corte_de_luz_en_todos_los_nodos_no_pierde_lo_que_se_contesto() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    let comando = cluster.reservar(3, 2);
    let reserva = reserva_de(&cluster, comando).expect("hay mayoría");

    // se apagan las tres máquinas: se pierde lo que estaba escrito sin esperar al disco, que
    // es el registro de commit de la reserva
    for id in 1..=3 {
        cluster.apagar(id);
    }
    for id in 1..=3 {
        assert!(!cluster.archivo(id).contains(&LineaLog::Commit(reserva)));
        cluster.revivir(id);
        // la entrada está anotada, pero al arrancar nadie sabe si se había confirmado
        assert_eq!(cluster.nodo(id).log().ultima_seq(), reserva);
        assert!(cluster.nodo(id).log().confirmado() < reserva);
        assert_eq!(estado_de(&cluster, id, reserva), None);
    }

    cluster.avanzar(ELECCION);
    let lider = cluster.lider().expect("están los tres");
    let comando = cluster.comando(lider, Comando::Estado { reserva });
    assert!(matches!(
        cluster.respuesta(comando),
        Some(Respuesta::Reserva {
            estado: EstadoReserva::Reservada,
            ..
        })
    ));
}
