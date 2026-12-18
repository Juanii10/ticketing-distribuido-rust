//! Vencimiento de las reservas. La entrada del log guarda cuánto dura la reserva, no a qué hora
//! vence. El líder cuenta esa duración con su reloj desde que aplica la reserva, y cuando se
//! cumple y la reserva sigue sin comprar escribe la entrada que la libera. La cuenta está solo en
//! su memoria: si cae, el líder que sigue cuenta la duración entera desde que empieza a atender.

use crate::ayudas::{ELECCION, estado_de, reserva_de};
use crate::cluster_simulado::{ClusterSimulado, EVENTO, LATIDO};
use nodo::comando::Comando;
use nodo::estado_reserva::EstadoReserva;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::pedido::Pedido;
use nodo::respuesta::Respuesta;

/// Cuánto duran las reservas en estos tests, en milisegundos.
const DURACION: u64 = 10_000;
/// Un día, en milisegundos.
const UN_DIA: u64 = 24 * 60 * 60 * 1_000;
/// Estado de una reserva que se liberó porque venció.
const VENCIDA: EstadoReserva = EstadoReserva::Cancelada(MotivoLiberacion::Vencio);

/// Cluster de tres nodos con el líder ya elegido, que es el 3.
fn cluster() -> ClusterSimulado {
    let mut cluster = ClusterSimulado::con(3, 100, DURACION);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(3));
    cluster
}

/// El líder reserva un asiento. Devuelve el id de la reserva.
fn reservar(cluster: &mut ClusterSimulado) -> u64 {
    let lider = cluster.lider().expect("hay líder");
    let comando = cluster.reservar(lider, 1);
    reserva_de(cluster, comando).expect("hay mayoría: tenía que reservar")
}

/// El `COMPRAR` de una reserva.
fn comprar(reserva: u64, operacion_id: &str) -> Comando {
    Comando::Comprar {
        reserva,
        operacion_id: operacion_id.to_string(),
        email: "ana@mail.com".to_string(),
        monto: 1_000,
    }
}

/// Una revisión de las que hace cada tanto quien retoma lo pendiente en ese nodo: le pregunta
/// qué reservas vencieron y le pide que las libere. Devuelve las que el nodo dio por vencidas.
fn revisar(cluster: &mut ClusterSimulado, nodo: u32) -> Vec<u64> {
    let vencidas = cluster.revisar(nodo);
    cluster.entregar_todo();
    vencidas
}

/// Adelanta el reloj del cluster hasta ese momento.
fn avanzar_hasta(cluster: &mut ClusterSimulado, momento: u64) {
    let ahora = cluster.instante().ms;
    cluster.avanzar(momento - ahora);
}

#[test]
fn la_entrada_guarda_cuanto_dura_la_reserva_y_no_a_que_hora_vence() {
    let mut cluster = cluster();
    let comando = cluster.reservar_con(3, "ana-1", 2);
    let Some(Respuesta::Reserva {
        id, duracion_ms, ..
    }) = cluster.respuesta(comando).cloned()
    else {
        panic!("hay mayoría: tenía que reservar");
    };
    assert_eq!(duracion_ms, DURACION);
    let entrada = cluster.nodo(3).log().entrada(id).expect("está en el log");
    assert_eq!(
        entrada.operacion.to_string(),
        format!("RESERVAR ana-1 {EVENTO} {id} {DURACION} 0-0-0 0-0-1")
    );
}

#[test]
fn el_lider_libera_la_reserva_cuando_se_cumple_su_duracion() {
    let mut cluster = cluster();
    let reserva = reservar(&mut cluster);

    // un milisegundo antes de cumplirse no la da por vencida
    cluster.avanzar(DURACION - 1);
    assert!(revisar(&mut cluster, 3).is_empty());
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );

    // se cumple: escribe la entrada que la libera, que llega a todos como cualquier otra
    cluster.avanzar(1);
    assert_eq!(revisar(&mut cluster, 3), [reserva]);
    cluster.avanzar(2 * LATIDO);
    for id in cluster.ids() {
        assert_eq!(estado_de(&cluster, id, reserva), Some(VENCIDA), "nodo {id}");
        let libres = cluster
            .nodo(id)
            .log()
            .replicado()
            .evento(EVENTO)
            .map(|e| e.libres());
        assert_eq!(libres, Some(500), "nodo {id}");
    }

    // y ya no la cuenta más
    assert!(revisar(&mut cluster, 3).is_empty());
}

#[test]
fn la_cuenta_empieza_cuando_el_lider_aplica_la_reserva() {
    let mut cluster = cluster();

    // la reserva tarda un latido en llegar a una mayoría: el líder la decide ahora y la aplica
    // recién cuando le contestan
    let comando = cluster.pedir(
        3,
        Comando::Reservar {
            id_pedido: "ana-1".to_string(),
            evento: EVENTO,
            cantidad: 1,
        },
    );
    let decidida = cluster.instante().ms;
    cluster.tic_todos(LATIDO);
    assert_eq!(cluster.respuesta(comando), None);
    cluster.entregar_todo();
    let reserva = reserva_de(&cluster, comando).expect("hay mayoría");
    let aplicada = cluster.instante().ms;

    // a la duración de haberla decidido todavía no venció
    avanzar_hasta(&mut cluster, decidida + DURACION);
    assert!(revisar(&mut cluster, 3).is_empty());

    // vence a la duración de haberla aplicado
    avanzar_hasta(&mut cluster, aplicada + DURACION);
    assert_eq!(revisar(&mut cluster, 3), [reserva]);
}

#[test]
fn la_hora_del_sistema_no_vence_ninguna_reserva() {
    let mut cluster = cluster();
    let comprada = reservar(&mut cluster);
    let otra = reservar(&mut cluster);
    let creadas = cluster.instante().ms;

    // la hora del sistema del líder salta un día para adelante. El tiempo no pasó: no vence
    // nada, y la reserva se puede comprar
    cluster.adelantar_hora(3, UN_DIA);
    cluster.avanzar(LATIDO);
    assert!(revisar(&mut cluster, 3).is_empty());
    let compra = cluster.comando(3, comprar(comprada, "op-1"));
    assert!(matches!(
        cluster.respuesta(compra),
        Some(Respuesta::Reserva {
            estado: EstadoReserva::Preparando,
            ..
        })
    ));

    // la otra vence cuando pasa su duración, medida con el reloj que cuenta intervalos
    avanzar_hasta(&mut cluster, creadas + DURACION - 1);
    assert!(revisar(&mut cluster, 3).is_empty());
    cluster.avanzar(1);
    assert_eq!(revisar(&mut cluster, 3), [otra]);
}

#[test]
fn un_lider_nuevo_cuenta_la_duracion_entera_desde_que_empieza_a_atender() {
    let mut cluster = cluster();
    let reserva = reservar(&mut cluster);
    let creada = cluster.instante().ms;

    // a mitad de la duración cae el líder, y con él la cuenta que llevaba
    cluster.avanzar(DURACION / 2);
    let caida = cluster.instante().ms;
    cluster.matar(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    assert!(cluster.nodo(2).atiende());
    // el nodo 2 empezó a contar en algún momento entre la caída y ahora
    let ya_atiende = cluster.instante().ms;

    // se cumple la duración desde que se creó la reserva: para el líder nuevo no venció
    avanzar_hasta(&mut cluster, creada + DURACION);
    assert!(revisar(&mut cluster, 2).is_empty());

    // tampoco a la duración entera de la caída, porque empezó a contar después
    avanzar_hasta(&mut cluster, caida + DURACION);
    assert!(revisar(&mut cluster, 2).is_empty());
    assert_eq!(
        estado_de(&cluster, 2, reserva),
        Some(EstadoReserva::Reservada)
    );

    // vence a la duración entera de que el líder nuevo empezó a atender. La reserva duró más
    // de una vez y media lo que decía su entrada
    avanzar_hasta(&mut cluster, ya_atiende + DURACION);
    assert_eq!(revisar(&mut cluster, 2), [reserva]);
    cluster.avanzar(2 * LATIDO);
    for id in [1, 2] {
        assert_eq!(estado_de(&cluster, id, reserva), Some(VENCIDA), "nodo {id}");
    }
}

#[test]
fn una_replica_no_vence_nada() {
    let mut cluster = cluster();
    let reserva = reservar(&mut cluster);
    cluster.avanzar(DURACION);

    // las réplicas tienen aplicada la misma reserva y no llevan ninguna cuenta
    for replica in [1, 2] {
        assert!(revisar(&mut cluster, replica).is_empty());
        let pedido = cluster.pedido(replica, Pedido::Vencer { reserva });
        assert!(matches!(
            cluster.respuesta(pedido),
            Some(Respuesta::NoLider(_))
        ));
    }
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );
}

#[test]
fn una_reserva_que_se_esta_comprando_o_se_cancelo_no_vence() {
    let mut cluster = cluster();
    let comprada = reservar(&mut cluster);
    let cancelada = reservar(&mut cluster);
    cluster.comando(3, comprar(comprada, "op-1"));
    cluster.comando(3, Comando::Cancelar { reserva: cancelada });

    cluster.avanzar(DURACION);
    assert!(revisar(&mut cluster, 3).is_empty());

    // y si igual llega el pedido de vencerla, el líder lo rechaza
    let pedido = cluster.pedido(3, Pedido::Vencer { reserva: comprada });
    assert!(matches!(
        cluster.respuesta(pedido),
        Some(Respuesta::Rechazado(_))
    ));
    assert_eq!(
        estado_de(&cluster, 3, comprada),
        Some(EstadoReserva::Preparando)
    );
}

#[test]
fn comprar_una_reserva_vencida_que_todavia_no_se_libero_se_rechaza() {
    let mut cluster = cluster();
    let reserva = reservar(&mut cluster);
    cluster.avanzar(DURACION);

    // la duración se cumplió y nadie revisó todavía: en el log la reserva sigue reservada
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );
    let ultima = cluster.nodo(3).log().ultima_seq();

    // el líder no la vende, y no anota nada
    let compra = cluster.comando(3, comprar(reserva, "op-1"));
    assert_eq!(
        cluster.respuesta(compra),
        Some(&Respuesta::Rechazado(format!("reserva {reserva} vencida")))
    );
    assert_eq!(cluster.nodo(3).log().ultima_seq(), ultima);

    // la revisión que sigue la libera
    assert_eq!(revisar(&mut cluster, 3), [reserva]);
    assert_eq!(estado_de(&cluster, 3, reserva), Some(VENCIDA));
}

#[test]
fn un_pedido_de_vencer_antes_de_tiempo_se_rechaza() {
    let mut cluster = cluster();
    let reserva = reservar(&mut cluster);
    cluster.avanzar(DURACION - 1);
    let ultima = cluster.nodo(3).log().ultima_seq();

    let pedido = cluster.pedido(3, Pedido::Vencer { reserva });
    assert!(matches!(
        cluster.respuesta(pedido),
        Some(Respuesta::Rechazado(_))
    ));
    assert_eq!(cluster.nodo(3).log().ultima_seq(), ultima);
    assert_eq!(
        estado_de(&cluster, 3, reserva),
        Some(EstadoReserva::Reservada)
    );
}
