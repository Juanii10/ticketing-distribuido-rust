//! Pedidos repetidos de clientes. Quien no supo si su pedido quedó, porque recibió `SIN_QUORUM` o
//! se le cortó la conexión, lo repite con el mismo id. Repetirlo no hace nada dos veces, aunque
//! en el medio haya cambiado el líder: el id viaja en la entrada del log y queda en el estado de
//! cada nodo que la aplica.

use crate::ayudas::{ELECCION, reserva_de};
use crate::cluster_simulado::{ClusterSimulado, EVENTO};
use nodo::comando::Comando;
use nodo::entrada_id::EntradaId;
use nodo::operacion::Operacion;
use nodo::pedido::Pedido;
use nodo::respuesta::Respuesta;

/// El `RESERVAR` de `cantidad` asientos con ese id de pedido.
fn reservar(id_pedido: &str, cantidad: usize) -> Comando {
    Comando::Reservar {
        id_pedido: id_pedido.to_string(),
        evento: EVENTO,
        cantidad,
    }
}

/// Cuántas entradas del log de un nodo cumplen la condición.
fn entradas_que(cluster: &ClusterSimulado, nodo: u32, es: fn(&Operacion) -> bool) -> usize {
    cluster
        .nodo(nodo)
        .log()
        .desde(1, usize::MAX)
        .iter()
        .filter(|entrada| es(&entrada.operacion))
        .count()
}

/// Cuántas reservas hay en el log de un nodo.
fn reservas_en_el_log(cluster: &ClusterSimulado, nodo: u32) -> usize {
    entradas_que(cluster, nodo, |operacion| {
        matches!(operacion, Operacion::Reservar { .. })
    })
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

#[test]
fn un_reservar_repetido_con_el_mismo_id_devuelve_la_misma_reserva() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    let primero = cluster.reservar_con(3, "ana-1", 2);
    let reserva = reserva_de(&cluster, primero).expect("hay mayoría");
    let ultima = cluster.nodo(3).log().ultima_seq();

    // el mismo pedido otra vez: la misma respuesta, y el líder no anota nada
    let repetido = cluster.reservar_con(3, "ana-1", 2);
    assert_eq!(cluster.respuesta(repetido), cluster.respuesta(primero));
    assert_eq!(cluster.nodo(3).log().ultima_seq(), ultima);
    assert_eq!(libres(&cluster, 3), Some(498));

    // con otro id es un pedido nuevo
    let otro = cluster.reservar_con(3, "ana-2", 2);
    assert_ne!(reserva_de(&cluster, otro), Some(reserva));
    assert_eq!(reservas_en_el_log(&cluster, 3), 2);
}

#[test]
fn un_reintento_espera_a_la_entrada_del_primer_intento_y_recibe_lo_mismo() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);

    // el primer intento queda anotado en el líder: sus REPLICAR todavía no llegaron a nadie
    let primero = cluster.pedir(3, reservar("ana-1", 2));
    let seq = cluster.nodo(3).log().ultima_seq();
    // el cliente repite el pedido. Con esa entrada sin confirmar el líder no decide nada
    let segundo = cluster.pedir(3, reservar("ana-1", 2));
    assert_eq!(cluster.nodo(3).log().ultima_seq(), seq);
    assert_eq!(cluster.respuesta(segundo), None);

    // cuando la entrada se confirma, el reintento encuentra el id y recibe esa reserva
    cluster.entregar_todo();
    assert_eq!(reserva_de(&cluster, primero), Some(seq));
    assert_eq!(cluster.respuesta(segundo), cluster.respuesta(primero));
    assert_eq!(cluster.nodo(3).log().ultima_seq(), seq);
}

#[test]
fn un_lider_nuevo_reconoce_el_reintento_de_un_pedido_que_el_anterior_no_llego_a_contestar() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(3));

    // la reserva llega al disco del nodo 2 y el líder cae antes de recibir su OK. Está en una
    // mayoría, pero nadie la confirmó y al cliente no se le contestó nada
    cluster.cortar(3, 1);
    let primero = cluster.pedir(3, reservar("ana-1", 2));
    let seq = cluster.nodo(3).log().ultima_seq();
    while cluster.nodo(2).log().ultima_seq() < seq {
        assert!(
            cluster.entregar_siguiente(),
            "la entrada no llegó al nodo 2"
        );
    }
    cluster.matar(3);
    assert_eq!(cluster.respuesta(primero), None);
    assert!(cluster.nodo(2).log().confirmado() < seq);

    // gana el nodo 2, que es el que la tiene, y la confirma con su entrada vacía
    cluster.unir();
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    let ultima = cluster.nodo(2).log().ultima_seq();

    // al cliente se le cortó la conexión y repite el pedido con el líder nuevo, que no fue quien
    // lo decidió: reconoce el id porque aplicó la entrada, y contesta esa reserva sin anotar otra
    let reintento = cluster.reservar_con(2, "ana-1", 2);
    assert_eq!(reserva_de(&cluster, reintento), Some(seq));
    assert_eq!(cluster.nodo(2).log().ultima_seq(), ultima);
    assert_eq!(reservas_en_el_log(&cluster, 2), 1);
    assert_eq!(libres(&cluster, 2), Some(498));
}

#[test]
fn un_reintento_cuya_primera_entrada_se_descarto_se_decide_como_pedido_nuevo() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);
    cluster.aislar(3);

    // el líder recién aislado anota la reserva y no la puede confirmar
    let primero = cluster.reservar_con(3, "ana-1", 1);
    let descartada = cluster.nodo(3).log().ultima_seq();
    cluster.avanzar(ELECCION);
    assert_eq!(cluster.respuesta(primero), Some(&Respuesta::SinQuorum));
    assert_eq!(cluster.lideres(), [2]);

    // el cliente repite el pedido con el líder nuevo, que no tiene esa entrada: no encuentra el
    // id, así que lo decide como un pedido que llega por primera vez
    let reintento = cluster.reservar_con(2, "ana-1", 1);
    let reserva = reserva_de(&cluster, reintento).expect("los nodos 1 y 2 son mayoría");
    assert_ne!(reserva, descartada);

    // cuando el nodo 3 vuelve descarta la suya. El pedido quedó con una sola reserva en todos
    cluster.unir();
    cluster.avanzar(2 * ELECCION);
    assert_eq!(cluster.lider(), Some(2));
    for id in cluster.ids() {
        let estado = cluster.nodo(id).log().replicado();
        let del_pedido = estado.reserva_por_pedido("ana-1").map(|(id, _)| id);
        assert_eq!(del_pedido, Some(reserva), "en el nodo {id}");
        assert_eq!(reservas_en_el_log(&cluster, id), 1);
        assert_eq!(libres(&cluster, id), Some(499));
    }

    // y un intento más recibe esa misma
    let otra_vez = cluster.reservar_con(2, "ana-1", 1);
    assert_eq!(reserva_de(&cluster, otra_vez), Some(reserva));
}

#[test]
fn un_validar_repetido_da_ok_con_el_mismo_id_y_entrada_usada_con_otro() {
    let mut cluster = ClusterSimulado::nuevo(3);
    cluster.avanzar(ELECCION);

    // una compra completa: la reserva, el COMPRAR, y el commit y el fin que el nodo anota
    // cuando pagos y mail le contestan
    let comando = cluster.reservar_con(3, "ana-1", 1);
    let Some(Respuesta::Reserva { id, asientos, .. }) = cluster.respuesta(comando).cloned() else {
        panic!("hay mayoría: tenía que reservar");
    };
    cluster.comando(
        3,
        Comando::Comprar {
            reserva: id,
            operacion_id: "op-1".to_string(),
            email: "ana@mail.com".to_string(),
            monto: 1_000,
        },
    );
    cluster.pedido(3, Pedido::Confirmar { reserva: id });
    cluster.pedido(3, Pedido::Terminar { reserva: id });
    let validar = |id_pedido: &str| Comando::Validar {
        id_pedido: id_pedido.to_string(),
        entrada: EntradaId {
            reserva: id,
            asiento: asientos[0],
        },
    };

    // el molinete lee la entrada: entra. Si repite ese mismo pedido es el mismo ingreso
    let primero = cluster.comando(3, validar("molinete-1"));
    assert_eq!(cluster.respuesta(primero), Some(&Respuesta::Ok));
    let repetido = cluster.comando(3, validar("molinete-1"));
    assert_eq!(cluster.respuesta(repetido), Some(&Respuesta::Ok));

    // cae el líder. El que lo reemplaza aplicó la misma entrada y contesta igual
    cluster.matar(3);
    cluster.avanzar(ELECCION);
    let lider = cluster.lider().expect("los nodos 1 y 2 son mayoría");
    let reintento = cluster.comando(lider, validar("molinete-1"));
    assert_eq!(cluster.respuesta(reintento), Some(&Respuesta::Ok));
    // otra lectura de la misma entrada es otro pedido: ya se usó
    let otro = cluster.comando(lider, validar("molinete-2"));
    assert_eq!(cluster.respuesta(otro), Some(&Respuesta::EntradaYaUsada));

    let validaciones = entradas_que(&cluster, lider, |operacion| {
        matches!(operacion, Operacion::Validar { .. })
    });
    assert_eq!(validaciones, 1);
    assert_eq!(cluster.nodo(lider).log().replicado().ingresados(EVENTO), 1);
}
