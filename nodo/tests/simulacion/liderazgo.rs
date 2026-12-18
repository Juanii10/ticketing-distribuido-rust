//! Lo que hace un nodo mientras es líder: la entrada vacía con la que asume, cuándo da algo por
//! confirmado y cuándo deja de serlo.

use crate::ayudas::{
    ELECCION, en, estado_de, nodo_suelto, nodo_suelto_con_lote, reserva_de, reservar,
};
use crate::cluster_simulado::{ClusterSimulado, EVENTO, LATIDO, UMBRAL};
use crate::en_vuelo::EnVuelo;
use nodo::accion::Accion;
use nodo::comando::Comando;
use nodo::entrada_log::EntradaLog;
use nodo::estado_nodo::EstadoNodo;
use nodo::estado_reserva::EstadoReserva;
use nodo::evento_nodo::EventoNodo;
use nodo::linea_log::LineaLog;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::operacion::Operacion;
use nodo::respuesta::Respuesta;
use nodo::respuesta_nodo::RespuestaNodo;
use nodo::rol::Rol;

/// El mensaje que el nodo le manda al nodo `a` entre esas acciones, si le manda alguno del tipo
/// que acepta `es`.
fn enviado(acciones: &[Accion], a: u32, es: fn(&MensajeNodo) -> bool) -> MensajeNodo {
    acciones
        .iter()
        .find_map(|accion| match accion {
            Accion::Enviar {
                a: destino,
                mensaje,
            } if *destino == a && es(mensaje) => Some(mensaje.clone()),
            _ => None,
        })
        .expect("el nodo no mandó ese mensaje")
}

/// El `REPLICAR` que el nodo le manda al nodo `a` entre esas acciones.
fn replicar_a(acciones: &[Accion], a: u32) -> MensajeNodo {
    enviado(acciones, a, |mensaje| {
        matches!(mensaje, MensajeNodo::Replicar { .. })
    })
}

/// Hace que el nodo se postule en `ahora` y que diez milisegundos después el nodo 1 lo acepte y
/// se sepa que el nodo 2 no contesta. Devuelve las acciones del momento en que asume.
fn hacer_lider(nodo: &mut EstadoNodo, ahora: u64) -> Vec<Accion> {
    let acciones = nodo.manejar(en(ahora), EventoNodo::Tic);
    let election = enviado(&acciones, 1, |mensaje| {
        matches!(mensaje, MensajeNodo::Election { .. })
    });
    let epoca = election.epoca();
    let acciones = nodo.manejar(
        en(ahora + 10),
        EventoNodo::Respuesta {
            de: 1,
            mensaje: election.clone(),
            respuesta: Some(RespuestaNodo::Acepto(epoca)),
        },
    );
    // tiene mayoría, pero no asume hasta saber qué contesta el que falta
    assert_eq!(acciones, []);
    assert!(matches!(nodo.rol(), Rol::Candidato { .. }));
    nodo.manejar(
        en(ahora + 10),
        EventoNodo::Respuesta {
            de: 2,
            mensaje: election,
            respuesta: None,
        },
    )
}

/// El nodo 1 le contesta al nodo eso a ese mensaje, en `ahora`.
fn contesta(
    nodo: &mut EstadoNodo,
    ahora: u64,
    mensaje: MensajeNodo,
    respuesta: RespuestaNodo,
) -> Vec<Accion> {
    nodo.manejar(
        en(ahora),
        EventoNodo::Respuesta {
            de: 1,
            mensaje,
            respuesta: Some(respuesta),
        },
    )
}

#[test]
fn la_entrada_vacia_va_y_vuelve_como_texto() {
    assert_eq!(Operacion::Vacia.to_string(), "VACIA");
    assert_eq!(Operacion::parsear("VACIA"), Ok(Operacion::Vacia));
    assert_eq!(Operacion::Vacia.reserva(), None);

    let linea = LineaLog::Entrada(EntradaLog {
        seq: 3,
        epoca: 8,
        operacion: Operacion::Vacia,
    });
    assert_eq!(linea.to_string(), "3 8 VACIA");
    assert_eq!(LineaLog::parsear("3 8 VACIA"), Ok(linea));

    let replicar = MensajeNodo::Replicar {
        id: 3,
        epoca: 8,
        seq_anterior: 1,
        epoca_anterior: 4,
        confirmado: 0,
        entradas: vec![(4, reservar(2, 1)), (8, Operacion::Vacia)],
    };
    assert_eq!(MensajeNodo::parsear(&replicar.to_string()), Ok(replicar));
}

#[test]
fn al_asumir_anota_una_entrada_vacia_y_no_atiende_hasta_que_la_tiene_una_mayoria() {
    let mut nodo = nodo_suelto(3);
    let acciones = hacer_lider(&mut nodo, UMBRAL);
    assert!(nodo.es_lider());
    assert!(!nodo.atiende());

    // primero se anuncia, después anota la entrada vacía y espera al disco, y recién ahí la manda
    let coordinator = MensajeNodo::Coordinator { id: 3, epoca: 5 };
    let replicar = MensajeNodo::Replicar {
        id: 3,
        epoca: 5,
        seq_anterior: 0,
        epoca_anterior: 0,
        confirmado: 0,
        entradas: vec![(5, Operacion::Vacia)],
    };
    let sin_avisos: Vec<Accion> = acciones
        .into_iter()
        .filter(|accion| !matches!(accion, Accion::Avisar(_)))
        .collect();
    assert_eq!(
        sin_avisos,
        vec![
            Accion::Enviar {
                a: 1,
                mensaje: coordinator.clone(),
            },
            Accion::Enviar {
                a: 2,
                mensaje: coordinator,
            },
            Accion::Anotar {
                lineas: vec![LineaLog::Entrada(EntradaLog {
                    seq: 1,
                    epoca: 5,
                    operacion: Operacion::Vacia,
                })],
                esperar_disco: true,
            },
            Accion::Enviar {
                a: 1,
                mensaje: replicar.clone(),
            },
            Accion::Enviar {
                a: 2,
                mensaje: replicar.clone(),
            },
        ]
    );

    // mientras la entrada vacía no está confirmada, a los clientes les contesta NO_LIDER
    let acciones = nodo.manejar(
        en(UMBRAL + 20),
        EventoNodo::Comando {
            id: 1,
            comando: Comando::Eventos,
        },
    );
    assert_eq!(
        acciones,
        vec![Accion::Responder {
            id: 1,
            respuesta: Respuesta::NoLider(None),
        }]
    );

    // una réplica contesta que la tiene en disco: con el líder son dos de tres
    let acciones = contesta(&mut nodo, UMBRAL + 30, replicar, RespuestaNodo::Ok(1));
    assert_eq!(
        acciones,
        vec![Accion::Anotar {
            lineas: vec![LineaLog::Commit(1)],
            esperar_disco: false,
        }]
    );
    assert!(nodo.atiende());
    let acciones = nodo.manejar(
        en(UMBRAL + 40),
        EventoNodo::Comando {
            id: 2,
            comando: Comando::Eventos,
        },
    );
    assert!(matches!(
        acciones.as_slice(),
        [Accion::Responder {
            id: 2,
            respuesta: Respuesta::Eventos(_),
        }]
    ));
}

#[test]
fn no_da_por_confirmada_una_entrada_de_otra_epoca_por_contar_replicas() {
    // el nodo 3 recibe la seq 1 del líder de la época 4, que cae sin confirmarla
    let mut nodo = nodo_suelto_con_lote(3, 1);
    nodo.manejar(
        en(10),
        EventoNodo::Mensaje(MensajeNodo::Replicar {
            id: 2,
            epoca: 4,
            seq_anterior: 0,
            epoca_anterior: 0,
            confirmado: 0,
            entradas: vec![(4, reservar(1, 1))],
        }),
    );
    nodo.manejar(en(200), EventoNodo::Tic);

    // pasa el umbral sin latidos: se postula, gana con la época 8 y anota su entrada vacía
    let acciones = hacer_lider(&mut nodo, 320);
    assert_eq!(nodo.log().epoca(), 8);
    assert_eq!(nodo.log().epoca_de(1), Some(4));
    assert_eq!(nodo.log().epoca_de(2), Some(8));

    // el nodo 1 no tiene nada: pide desde la seq 1, y el líder se la manda
    let acciones = contesta(
        &mut nodo,
        340,
        replicar_a(&acciones, 1),
        RespuestaNodo::Falta(1),
    );
    let con_la_vieja = replicar_a(&acciones, 1);
    assert!(matches!(
        &con_la_vieja,
        MensajeNodo::Replicar { seq_anterior: 0, entradas, .. } if entradas[..] == [(4, reservar(1, 1))]
    ));

    // la seq 1 ya está en el líder y en el nodo 1, que son mayoría, pero es de la época 4: no se
    // confirma por eso
    let acciones = contesta(&mut nodo, 350, con_la_vieja, RespuestaNodo::Ok(1));
    assert_eq!(nodo.log().confirmado(), 0);
    assert!(!nodo.atiende());
    assert!(
        !acciones
            .iter()
            .any(|accion| matches!(accion, Accion::Anotar { .. }))
    );

    // cuando la mayoría tiene la entrada vacía, que es de la época 8, quedan confirmadas las dos
    let acciones = contesta(
        &mut nodo,
        360,
        replicar_a(&acciones, 1),
        RespuestaNodo::Ok(2),
    );
    assert_eq!(
        acciones,
        vec![Accion::Anotar {
            lineas: vec![LineaLog::Commit(2)],
            esperar_disco: false,
        }]
    );
    assert_eq!(nodo.log().confirmado(), 2);
    assert!(nodo.atiende());
}

#[test]
fn una_entrada_de_otra_epoca_puede_estar_en_una_mayoria_y_despues_descartarse() {
    let mut cluster = ClusterSimulado::con_lote(3, 1);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(3));
    let primera = cluster.nodo(3).log().epoca();

    // el líder anota una reserva en la seq 2 y cae antes de mandársela a nadie
    cluster.perder_replicar_de(3);
    let pedido = cluster.reservar(3, 1);
    cluster.matar(3);

    // el nodo 2 gana la elección con el ACEPTO del 1, anota su entrada vacía, también en la
    // seq 2, y cae antes de mandarla
    cluster.perder_replicar_de(2);
    let mut vueltas = 0;
    while cluster.lideres() != [2] {
        cluster.avanzar(25);
        vueltas += 1;
        assert!(vueltas < 400, "el nodo 2 no asume");
    }
    let segunda = cluster.nodo(2).log().epoca();
    cluster.matar(2);
    cluster.dejar_pasar_replicar();

    // vuelve el nodo 3 y gana, porque su log es más largo que el del 1. Le manda su seq 2, la
    // de la primera época. Los mensajes se entregan de a uno hasta que esa entrada está en el
    // nodo 1 y lo próximo que va a llegar es la entrada vacía del líder
    cluster.revivir(3);
    let mut vueltas = 0;
    'entrega: loop {
        cluster.tic_todos(25);
        while let Some(item) = cluster.proximo() {
            let sale_la_vacia = matches!(
                item,
                EnVuelo::Ida {
                    de: 3,
                    a: 1,
                    mensaje: MensajeNodo::Replicar { seq_anterior: 2, entradas, .. },
                } if !entradas.is_empty()
            );
            if sale_la_vacia && cluster.log(1) == [(1, primera), (2, primera)] {
                break 'entrega;
            }
            cluster.entregar_siguiente();
        }
        vueltas += 1;
        assert!(vueltas < 400, "el nodo 3 no llegó a replicar su seq 2");
    }

    // la reserva está en el disco de los nodos 1 y 3, que son mayoría. Pero es de una época
    // anterior a la del líder, y el líder no la da por confirmada
    assert!(cluster.nodo(3).es_lider());
    assert_eq!(cluster.nodo(3).log().confirmado(), 1);
    assert_eq!(cluster.respuesta(pedido), None);

    // y hace bien: cae antes de que su entrada vacía le llegue a nadie, vuelve el nodo 2 y gana
    // la elección, porque su última entrada es de una época mayor que la del nodo 1
    cluster.perder_siguiente();
    cluster.matar(3);
    cluster.revivir(2);
    cluster.avanzar(2 * ELECCION);
    assert_eq!(cluster.lider(), Some(2));

    // el nodo 1 reemplazó la reserva por la entrada del nodo 2. Si el nodo 3 la hubiera dado
    // por confirmada, acá se habría perdido una venta confirmada
    assert_eq!(cluster.log(1), cluster.log(2));
    assert_eq!(cluster.nodo(1).log().epoca_de(2), Some(segunda));
    let libres = cluster
        .nodo(1)
        .log()
        .replicado()
        .evento(EVENTO)
        .map(|evento| evento.libres());
    assert_eq!(libres, Some(500));
}

#[test]
fn un_lider_aislado_deja_de_serlo_al_pasar_el_umbral_y_ya_no_contesta_lecturas() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    cluster.aislar(3);

    // todavía no pasó el umbral desde la última respuesta: sigue siendo líder y contesta
    cluster.avanzar(UMBRAL / 2);
    let comando = cluster.comando(3, Comando::Eventos);
    assert!(matches!(
        cluster.respuesta(comando),
        Some(Respuesta::Eventos(_))
    ));

    cluster.avanzar(UMBRAL);
    assert!(!cluster.nodo(3).es_lider());
    assert!(cluster.hubo_aviso("nodo 3: pasó el umbral sin que me conteste una mayoría"));
    let comando = cluster.comando(3, Comando::Eventos);
    assert_eq!(cluster.respuesta(comando), Some(&Respuesta::NoLider(None)));
}

#[test]
fn con_cinco_nodos_el_lider_sigue_con_dos_replicas_y_se_baja_con_una() {
    let mut cluster = ClusterSimulado::nuevo(5);
    cluster.avanzar(ELECCION);
    cluster.matar(1);
    cluster.matar(2);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(5));
    let comando = cluster.reservar(5, 1);
    assert!(reserva_de(&cluster, comando).is_some());

    cluster.matar(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lideres(), Vec::<u32>::new());
    let comando = cluster.reservar(5, 1);
    assert_eq!(cluster.respuesta(comando), Some(&Respuesta::NoLider(None)));
}

#[test]
fn un_lider_que_estuvo_detenido_no_contesta_con_lo_que_sabia() {
    let mut nodo = nodo_suelto(3);
    let acciones = hacer_lider(&mut nodo, UMBRAL);
    contesta(
        &mut nodo,
        UMBRAL + 20,
        replicar_a(&acciones, 1),
        RespuestaNodo::Ok(1),
    );
    assert!(nodo.atiende());

    // el proceso queda detenido mucho más que el umbral, y lo primero que le llega al
    // reanudarse es una lectura: en ese tiempo los demás pudieron elegir a otro y vender
    let acciones = nodo.manejar(
        en(6 * UMBRAL),
        EventoNodo::Comando {
            id: 9,
            comando: Comando::Eventos,
        },
    );
    assert!(acciones.contains(&Accion::Responder {
        id: 9,
        respuesta: Respuesta::NoLider(None),
    }));
    assert!(!nodo.es_lider());
}

#[test]
fn un_lider_que_estuvo_detenido_vuelve_como_replica_del_que_lo_reemplazo() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    cluster.pausar(3);
    cluster.avanzar(ELECCION);
    // el nodo 3 no se enteró de nada: los otros dos eligieron al 2
    assert_eq!(cluster.lideres(), [2, 3]);
    let comando = cluster.reservar(2, 2);
    let reserva = reserva_de(&cluster, comando).expect("los nodos 1 y 2 son mayoría");

    cluster.reanudar(3);
    cluster.avanzar(2 * ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    assert!(matches!(cluster.nodo(3).rol(), Rol::Replica { .. }));
    assert_eq!(cluster.log(3), cluster.log(2));
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );
}

#[test]
fn sin_mayoria_la_entrada_queda_anotada_y_el_cliente_recibe_sin_quorum() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    cluster.matar(1);
    cluster.matar(2);

    let primero = cluster.reservar(3, 2);
    let segundo = cluster.reservar(3, 2);
    let seq = cluster.nodo(3).log().ultima_seq();
    assert_eq!(cluster.respuesta(primero), None);

    // pasa el umbral sin mayoría y el líder se baja. La primera reserva quedó anotada y todavía
    // no se sabe si va a quedar; la segunda no se llegó a decidir
    cluster.avanzar(UMBRAL + LATIDO);
    assert_eq!(cluster.respuesta(primero), Some(&Respuesta::SinQuorum));
    assert_eq!(cluster.respuesta(segundo), Some(&Respuesta::NoLider(None)));
    assert_eq!(cluster.nodo(3).log().ultima_seq(), seq);
    assert!(cluster.nodo(3).log().confirmado() < seq);
    assert_eq!(estado_de(&cluster, 3, seq), None);

    // vuelve una réplica: gana la elección el nodo 3, que tiene el log más completo, y la
    // entrada que había quedado se confirma
    cluster.revivir(1);
    cluster.avanzar(2 * ELECCION);
    assert_eq!(cluster.lider(), Some(3));
    for id in [1, 3] {
        assert_eq!(estado_de(&cluster, id, seq), Some(EstadoReserva::Reservada));
    }
}

#[test]
fn un_lider_aislado_que_vuelve_no_le_gana_a_quien_tiene_el_log_mas_completo() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    cluster.aislar(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lideres(), [2]);
    let comando = cluster.reservar(2, 2);
    let reserva = reserva_de(&cluster, comando).expect("los nodos 1 y 2 son mayoría");

    // aislado, el nodo 3 se postuló varias veces sin que nadie le conteste, y su época quedó
    // por encima de la del líder
    let aislado = cluster.nodo(3).log().epoca();
    assert!(aislado > cluster.nodo(2).log().epoca());

    // cuando vuelve, esa época obliga a una elección nueva. No la gana él: su log es más corto
    cluster.unir();
    cluster.avanzar(2 * ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    assert!(cluster.nodo(2).log().epoca() > aislado);
    assert_eq!(cluster.nodo(3).coordinador(), Some(2));
    assert_eq!(cluster.log(3), cluster.log(2));
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );
}

#[test]
fn lo_que_un_lider_aislado_anoto_sin_mayoria_se_descarta_cuando_sigue_al_nuevo() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    let vieja = cluster.nodo(3).log().epoca();
    cluster.aislar(3);

    // el líder recién aislado toma una escritura que no va a poder confirmar
    let perdida = cluster.reservar(3, 1);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.respuesta(perdida), Some(&Respuesta::SinQuorum));
    assert_eq!(cluster.log(3), [(1, vieja), (2, vieja)]);

    // mientras tanto el líder nuevo confirma otra cosa en esa secuencia
    let comando = cluster.reservar(2, 3);
    let reserva = reserva_de(&cluster, comando).expect("los nodos 1 y 2 son mayoría");

    cluster.unir();
    cluster.avanzar(2 * ELECCION);
    // el nodo 3 reemplazó su entrada por la del líder nuevo. En el archivo quedaron las dos,
    // y en su estado solo lo que se confirmó
    assert_eq!(cluster.lider(), Some(2));
    assert_eq!(cluster.log(3), cluster.log(2));
    assert_ne!(cluster.nodo(3).log().epoca_de(2), Some(vieja));
    let en_la_seq_2 = cluster
        .archivo(3)
        .iter()
        .filter(|linea| matches!(linea, LineaLog::Entrada(entrada) if entrada.seq == 2))
        .count();
    assert_eq!(en_la_seq_2, 2);
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );
    let libres = cluster
        .nodo(3)
        .log()
        .replicado()
        .evento(EVENTO)
        .map(|evento| evento.libres());
    assert_eq!(libres, Some(497));
}
