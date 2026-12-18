//! Corridas al azar: en cada paso pasa una cosa elegida al azar entre entregar un mensaje,
//! perderlo, dejar pasar el tiempo, un pedido de un cliente, una revisión de las reservas
//! vencidas, la caída o la vuelta de un nodo, un corte de red o un proceso detenido. Parte de los
//! pedidos son reintentos: repiten el id de uno anterior. Las reservas duran poco, así algunas
//! vencen en el medio. El cluster simulado controla después de cada evento lo que el protocolo
//! tiene que cumplir siempre; al final se arregla todo y se mira que el cluster se recupere, que
//! no falte nada de lo que se le contestó a un cliente, que ningún pedido haya quedado hecho dos
//! veces y que no quede ninguna reserva sin vencer.
//!
//! El azar sale de una semilla, así que una corrida que falla se repite igual con esa semilla.

use crate::ayudas::ELECCION;
use crate::azar::Azar;
use crate::cluster_simulado::{ClusterSimulado, EVENTO, LATIDO};
use nodo::comando::Comando;
use nodo::operacion::Operacion;
use nodo::respuesta::Respuesta;
use std::collections::BTreeSet;

/// Cuánto duran las reservas en las corridas, en milisegundos. Es poco para que venzan mientras
/// pasa todo lo demás.
const DURACION: u64 = 400;

/// Una corrida de `pasos` pasos al azar sobre un cluster de `nodos` nodos.
fn corrida(semilla: u64, nodos: u32, pasos: usize) {
    // si la corrida falla, esto es lo último que queda impreso
    println!("semilla {semilla} con {nodos} nodos");
    let mut azar = Azar::nuevo(semilla);
    let mut cluster = ClusterSimulado::con(nodos, azar.entre(1, 3) as usize, DURACION);
    let mut pedidos = Vec::new();
    for _ in 0..pasos {
        match azar.entre(0, 99) {
            0..=44 => {
                if let Some(posicion) = azar.uno(&cluster.listos()) {
                    cluster.entregar_uno(posicion);
                }
            }
            45..=61 => cluster.tic_todos(azar.entre(5, 40)),
            62..=64 => {
                // la revisión de un nodo cualquiera: solo el que atiende da algo por vencido
                if let Some(id) = azar.uno(&cluster.atendiendo()) {
                    cluster.revisar(id);
                }
            }
            65..=79 => {
                if let Some(id) = azar.uno(&cluster.atendiendo()) {
                    let cantidad = azar.entre(1, 3) as usize;
                    // uno de cada cuatro es un cliente que repite un pedido anterior, con su id
                    let id_pedido = match azar.entre(0, 3) {
                        0 if !pedidos.is_empty() => {
                            let (_, anterior) =
                                &pedidos[azar.entre(0, pedidos.len() as u64 - 1) as usize];
                            String::clone(anterior)
                        }
                        _ => format!("p-{}", pedidos.len()),
                    };
                    let numero = cluster.pedir(
                        id,
                        Comando::Reservar {
                            id_pedido: id_pedido.clone(),
                            evento: EVENTO,
                            cantidad,
                        },
                    );
                    pedidos.push((numero, id_pedido));
                }
            }
            80..=83 => {
                if let Some(posicion) = azar.uno(&cluster.listos()) {
                    cluster.perder_uno(posicion);
                }
            }
            84..=86 => {
                if let Some(id) = azar.uno(&cluster.atendiendo()) {
                    if azar.entre(0, 1) == 0 {
                        cluster.matar(id);
                    } else {
                        cluster.apagar(id);
                    }
                }
            }
            87..=90 => {
                if let Some(id) = azar.uno(&cluster.caidos()) {
                    cluster.revivir(id);
                }
            }
            91..=92 => {
                let ids = cluster.ids();
                if let (Some(a), Some(b)) = (azar.uno(&ids), azar.uno(&ids))
                    && a != b
                {
                    cluster.cortar(a, b);
                }
            }
            93..=95 => cluster.unir(),
            96..=97 => {
                if let Some(id) = azar.uno(&cluster.atendiendo()) {
                    cluster.pausar(id);
                }
            }
            _ => {
                if let Some(id) = azar.uno(&cluster.detenidos()) {
                    cluster.reanudar(id);
                }
            }
        }
    }

    // se arregla todo y se le da tiempo al cluster
    cluster.unir();
    for id in cluster.detenidos() {
        cluster.reanudar(id);
    }
    for id in cluster.caidos() {
        cluster.revivir(id);
    }
    cluster.avanzar(5 * ELECCION);

    // con el cluster sano pasa la duración de las reservas y el líder revisa: las que quedaron
    // sin comprar vencen todas, también las que venía contando un líder que cayó
    let lider = cluster.lider().expect("no quedó un único líder");
    cluster.avanzar(DURACION);
    cluster.revisar(lider);
    cluster.avanzar(2 * LATIDO);
    for id in cluster.ids() {
        let reservadas = cluster.nodo(id).log().replicado().reservadas();
        assert!(
            reservadas.is_empty(),
            "en el nodo {id} quedaron reservas sin vencer: {reservadas:?}"
        );
    }

    // queda un líder, y todos los nodos con el mismo log, confirmado entero
    let lider = cluster.lider().expect("no quedó un único líder");
    let log = cluster.log(lider);
    let ultima = cluster.nodo(lider).log().ultima_seq();
    for id in cluster.ids() {
        assert_eq!(cluster.log(id), log, "el log del nodo {id} es distinto");
        assert_eq!(
            cluster.nodo(id).log().confirmado(),
            ultima,
            "el nodo {id} no tiene todo confirmado"
        );
    }

    // toda reserva que se le contestó a un cliente está, con los mismos asientos, y es la de su
    // id de pedido: a todos los intentos de un mismo pedido se les contestó la misma
    let estado = cluster.nodo(lider).log().replicado();
    for (numero, id_pedido) in &pedidos {
        if let Some(Respuesta::Reserva { id, asientos, .. }) = cluster.respuesta(*numero) {
            let reserva = estado
                .reserva(*id)
                .unwrap_or_else(|| panic!("se perdió la reserva {id}, que se había contestado"));
            assert_eq!(&reserva.asientos, asientos);
            assert_eq!(
                estado
                    .reserva_por_pedido(id_pedido)
                    .map(|(de_ese, _)| de_ese),
                Some(*id),
                "al pedido {id_pedido} se le contestó la reserva {id}, que no es la suya"
            );
        }
    }

    // ningún pedido dejó dos reservas en el log, por más veces que se haya repetido
    let mut con_reserva = BTreeSet::new();
    for entrada in cluster.nodo(lider).log().desde(1, usize::MAX) {
        if let Operacion::Reservar { id_pedido, .. } = &entrada.operacion {
            assert!(
                con_reserva.insert(id_pedido.clone()),
                "el pedido {id_pedido} tiene dos reservas en el log"
            );
        }
    }
}

/// Cuántas corridas hace cada test. Para hacer más: `CAOS_CORRIDAS=5000 cargo test`.
fn corridas(por_defecto: u64) -> u64 {
    std::env::var("CAOS_CORRIDAS")
        .ok()
        .and_then(|valor| valor.parse().ok())
        .unwrap_or(por_defecto)
}

#[test]
fn corridas_al_azar_con_tres_nodos() {
    for semilla in 0..corridas(300) {
        corrida(semilla, 3, 400);
    }
}

#[test]
fn corridas_al_azar_con_cinco_nodos() {
    for semilla in 0..corridas(200) {
        corrida(1_000_000 + semilla, 5, 500);
    }
}
