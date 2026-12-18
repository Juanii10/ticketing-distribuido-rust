//! La compra en el log. Cada paso del commit en dos fases es una entrada: la que empieza la
//! fase 1, el commit o el abort, y la que dice que la compra terminó. Los mensajes a pagos y a
//! mail no pasan por la máquina de estados del nodo, así que acá el test hace de la tarea que
//! lleva la compra y le pide al nodo cada paso, como si los servicios ya hubieran contestado.
//! Lo que se prueba es que con lo confirmado en el log alcanza para que otro nodo la siga.

use crate::ayudas::{ELECCION, estado_de, reserva_de};
use crate::cluster_simulado::{ClusterSimulado, EVENTO, LATIDO};
use nodo::comando::Comando;
use nodo::estado_reserva::EstadoReserva;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;
use nodo::pedido::Pedido;
use nodo::respuesta::Respuesta;

/// Estado de una reserva cuya compra se abortó.
const ABORTADA: EstadoReserva = EstadoReserva::Cancelada(MotivoLiberacion::Rechazado);

/// Cluster de tres nodos con el líder ya elegido, que es el 3.
fn cluster() -> ClusterSimulado {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(3));
    cluster
}

/// El líder reserva dos asientos y recibe el `COMPRAR` de esa reserva, que queda en la fase 1.
/// Devuelve el id de la reserva.
fn empezar_compra(cluster: &mut ClusterSimulado, operacion_id: &str) -> u64 {
    let lider = cluster.lider().expect("hay líder");
    let comando = cluster.reservar(lider, 2);
    let reserva = reserva_de(cluster, comando).expect("hay mayoría: tenía que reservar");
    cluster.comando(
        lider,
        Comando::Comprar {
            reserva,
            operacion_id: operacion_id.to_string(),
            email: "ana@mail.com".to_string(),
            monto: 1_000,
        },
    );
    reserva
}

/// Las compras que ese nodo tiene que seguir, que es lo que le contesta a la tarea que retoma lo
/// pendiente.
fn a_medias(cluster: &ClusterSimulado, nodo: u32) -> Vec<u64> {
    cluster.nodo(nodo).por_retomar(cluster.instante()).1
}

/// Asientos libres del evento según lo que tiene aplicado un nodo.
fn libres(cluster: &ClusterSimulado, nodo: u32) -> Option<usize> {
    cluster
        .nodo(nodo)
        .log()
        .replicado()
        .evento(EVENTO)
        .map(|evento| evento.libres())
}

/// Las operaciones del log de un nodo que tocan esa reserva, como texto y sin los datos.
fn pasos(cluster: &ClusterSimulado, nodo: u32, reserva: u64) -> Vec<String> {
    cluster
        .nodo(nodo)
        .log()
        .desde(1, usize::MAX)
        .iter()
        .filter(|entrada| entrada.operacion.reserva() == Some(reserva))
        .map(|entrada| {
            let texto = entrada.operacion.to_string();
            texto.split(' ').next().unwrap_or_default().to_string()
        })
        .collect()
}

#[test]
fn una_compra_son_cuatro_entradas_y_cada_paso_queda_en_todos_los_nodos() {
    let mut cluster = cluster();
    let reserva = empezar_compra(&mut cluster, "op-1");
    for (pedido, estado) in [
        (Pedido::Confirmar { reserva }, EstadoReserva::Confirmada),
        (Pedido::Terminar { reserva }, EstadoReserva::Terminada),
    ] {
        let numero = cluster.pedido(3, pedido);
        // la respuesta sale con la entrada ya confirmada por la mayoría
        assert!(matches!(
            cluster.respuesta(numero),
            Some(Respuesta::Reserva { estado: e, .. }) if *e == estado
        ));
    }
    cluster.avanzar(2 * LATIDO);
    for id in [1, 2, 3] {
        assert_eq!(
            pasos(&cluster, id, reserva),
            ["RESERVAR", "PREPARAR", "CONFIRMAR", "TERMINAR"],
            "nodo {id}"
        );
        assert_eq!(
            estado_de(&cluster, id, reserva),
            Some(EstadoReserva::Terminada)
        );
    }
    assert!(a_medias(&cluster, 3).is_empty());
}

#[test]
fn un_lider_nuevo_encuentra_en_el_log_cada_compra_a_medias_y_la_sigue() {
    let mut cluster = cluster();
    let sin_decidir = empezar_compra(&mut cluster, "op-1");
    let confirmada = empezar_compra(&mut cluster, "op-2");
    cluster.pedido(
        3,
        Pedido::Confirmar {
            reserva: confirmada,
        },
    );
    let abortada = empezar_compra(&mut cluster, "op-3");
    cluster.pedido(3, Pedido::Abortar { reserva: abortada });
    let terminada = empezar_compra(&mut cluster, "op-4");
    cluster.pedido(3, Pedido::Confirmar { reserva: terminada });
    cluster.pedido(3, Pedido::Terminar { reserva: terminada });
    let comando = cluster.reservar(3, 1);
    let sin_comprar = reserva_de(&cluster, comando).expect("hay mayoría: tenía que reservar");
    assert_eq!(a_medias(&cluster, 3), [sin_decidir, confirmada, abortada]);

    // cae el líder. Una réplica tiene lo mismo aplicado, pero no sigue ninguna compra
    cluster.avanzar(2 * LATIDO);
    cluster.matar(3);
    assert!(a_medias(&cluster, 2).is_empty());

    // el que asume encuentra las tres, cada una en el punto en que quedó
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    assert_eq!(a_medias(&cluster, 2), [sin_decidir, confirmada, abortada]);
    assert_eq!(
        estado_de(&cluster, 2, sin_decidir),
        Some(EstadoReserva::Preparando)
    );
    assert_eq!(
        estado_de(&cluster, 2, confirmada),
        Some(EstadoReserva::Confirmada)
    );
    assert_eq!(estado_de(&cluster, 2, abortada), Some(ABORTADA));

    // repite el PREPARE de la primera, que esta vez se confirma, y después de avisarles a los
    // servicios anota que terminaron las tres
    cluster.pedido(
        2,
        Pedido::Confirmar {
            reserva: sin_decidir,
        },
    );
    for reserva in [sin_decidir, confirmada, abortada] {
        cluster.pedido(2, Pedido::Terminar { reserva });
    }
    assert!(a_medias(&cluster, 2).is_empty());
    cluster.avanzar(2 * LATIDO);
    for id in [1, 2] {
        for reserva in [sin_decidir, confirmada, terminada] {
            assert_eq!(
                estado_de(&cluster, id, reserva),
                Some(EstadoReserva::Terminada),
                "nodo {id}, reserva {reserva}"
            );
        }
        assert_eq!(estado_de(&cluster, id, abortada), Some(ABORTADA));
        assert_eq!(
            estado_de(&cluster, id, sin_comprar),
            Some(EstadoReserva::Reservada)
        );
    }
}

#[test]
fn de_la_fase_1_sale_una_sola_decision_aunque_dos_tareas_sigan_la_misma_compra() {
    let mut cluster = cluster();
    let antes = libres(&cluster, 3);
    let reserva = empezar_compra(&mut cluster, "op-1");

    // a una tarea le venció la espera del PREPARE y a la otra le contestaron los dos READY: la
    // decisión es la que el líder anota primero, y el otro pedido se rechaza
    let abort = cluster.pedido(3, Pedido::Abortar { reserva });
    let commit = cluster.pedido(3, Pedido::Confirmar { reserva });
    assert!(matches!(
        cluster.respuesta(abort),
        Some(Respuesta::Reserva {
            estado: ABORTADA,
            ..
        })
    ));
    assert!(matches!(
        cluster.respuesta(commit),
        Some(Respuesta::Rechazado(_))
    ));
    cluster.avanzar(2 * LATIDO);
    for id in [1, 2, 3] {
        assert_eq!(
            pasos(&cluster, id, reserva),
            ["RESERVAR", "PREPARAR", "ABORTAR"],
            "nodo {id}"
        );
        // el abort ya liberó los asientos, aunque falte avisarles a pagos y a mail
        assert_eq!(libres(&cluster, id), antes, "nodo {id}");
    }
    assert_eq!(a_medias(&cluster, 3), [reserva]);

    // cuando los servicios contestan el ABORT se anota que terminó, y no queda nada por seguir
    cluster.pedido(3, Pedido::Terminar { reserva });
    assert!(a_medias(&cluster, 3).is_empty());
    assert_eq!(estado_de(&cluster, 3, reserva), Some(ABORTADA));
    let de_mas = cluster.pedido(3, Pedido::Terminar { reserva });
    assert!(matches!(
        cluster.respuesta(de_mas),
        Some(Respuesta::Rechazado(_))
    ));
}

#[test]
fn un_commit_que_no_llego_a_la_mayoria_no_vale_y_el_lider_nuevo_decide_de_nuevo() {
    let mut cluster = cluster();
    let reserva = empezar_compra(&mut cluster, "op-1");
    cluster.avanzar(2 * LATIDO);

    // el líder queda aislado justo cuando anota el commit: no junta la mayoría, así que no le
    // contesta OK al cliente ni manda el COMMIT a pagos
    cluster.aislar(3);
    let commit = cluster.pedido(3, Pedido::Confirmar { reserva });
    assert_eq!(cluster.respuesta(commit), None);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.respuesta(commit), Some(&Respuesta::SinQuorum));
    assert!(matches!(
        cluster.nodo(3).log().desde(1, usize::MAX).last(),
        Some(entrada) if matches!(entrada.operacion, Operacion::Confirmar { .. })
    ));

    // el líder nuevo no tiene esa entrada: para él la compra sigue en la fase 1. Repite el
    // PREPARE y esta vez pagos no contesta a tiempo, así que la aborta
    assert_eq!(cluster.lideres(), [2]);
    assert_eq!(a_medias(&cluster, 2), [reserva]);
    assert_eq!(
        estado_de(&cluster, 2, reserva),
        Some(EstadoReserva::Preparando)
    );
    let abort = cluster.pedido(2, Pedido::Abortar { reserva });
    assert!(matches!(
        cluster.respuesta(abort),
        Some(Respuesta::Reserva {
            estado: ABORTADA,
            ..
        })
    ));
    cluster.pedido(2, Pedido::Terminar { reserva });

    // el que estaba aislado vuelve, descarta su commit y queda con lo que decidió el nuevo
    cluster.unir();
    cluster.avanzar(2 * ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    assert_eq!(cluster.log(3), cluster.log(2));
    for id in [1, 2, 3] {
        assert_eq!(
            pasos(&cluster, id, reserva),
            ["RESERVAR", "PREPARAR", "ABORTAR", "TERMINAR"],
            "nodo {id}"
        );
        assert_eq!(estado_de(&cluster, id, reserva), Some(ABORTADA));
    }
}
