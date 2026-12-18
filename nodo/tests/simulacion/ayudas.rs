//! Ayudas comunes a los tests del cluster simulado.

use crate::cluster_simulado::{ClusterSimulado, EVENTO, INICIO_UNIX, LATIDO, UMBRAL};
use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::config::Config;
use nodo::estado_nodo::EstadoNodo;
use nodo::estado_replicado::EstadoReplicado;
use nodo::estado_reserva::EstadoReserva;
use nodo::estrategia_sincronizacion::EstrategiaSincronizacion;
use nodo::instante::Instante;
use nodo::log_nodo::LogNodo;
use nodo::operacion::Operacion;
use nodo::respuesta::Respuesta;
use std::sync::Arc;

/// Tiempo de sobra para que termine una elección.
pub const ELECCION: u64 = 10 * UMBRAL;

/// Momento `ms` del reloj de un nodo suelto.
pub fn en(ms: u64) -> Instante {
    Instante {
        ms,
        unix_ms: INICIO_UNIX + ms,
    }
}

/// El nodo `id` de un cluster de tres, recién arrancado y con el log vacío, sin cluster
/// alrededor: el test le pasa los eventos y mira las acciones.
pub fn nodo_suelto(id: u32) -> EstadoNodo {
    nodo_suelto_con_lote(id, 100)
}

/// Como `nodo_suelto`, pero cuando es líder manda hasta `lote` entradas por mensaje.
pub fn nodo_suelto_con_lote(id: u32, lote: usize) -> EstadoNodo {
    let texto = "1 127.0.0.1:7001 127.0.0.1:8001\n\
                 2 127.0.0.1:7002 127.0.0.1:8002\n\
                 3 127.0.0.1:7003 127.0.0.1:8003\n";
    let mut config = Config::desde_texto(id, texto, LATIDO, 3).expect("configuración válida");
    config.sincronizacion = EstrategiaSincronizacion::Lote(lote);
    let estado = EstadoReplicado::nuevo(vec![Evento::nuevo(
        EVENTO,
        "Prueba",
        vec![Zona::nueva(1, 20)],
    )]);
    EstadoNodo::nuevo(Arc::new(config), LogNodo::nuevo(estado), en(0))
}

/// `RESERVAR` del asiento `numero` con id de reserva `reserva`.
pub fn reservar(reserva: u64, numero: u16) -> Operacion {
    Operacion::Reservar {
        id_pedido: format!("p-{reserva}"),
        evento: EVENTO,
        reserva,
        duracion_ms: 300_000,
        asientos: vec![AsientoId::nuevo(0, 0, numero)],
    }
}

/// Id de la reserva que devolvió un `RESERVAR`, si se le contestó con una.
pub fn reserva_de(cluster: &ClusterSimulado, comando: u64) -> Option<u64> {
    match cluster.respuesta(comando) {
        Some(Respuesta::Reserva { id, .. }) => Some(*id),
        _ => None,
    }
}

/// Estado de una reserva según lo que tiene aplicado un nodo.
pub fn estado_de(cluster: &ClusterSimulado, nodo: u32, reserva: u64) -> Option<EstadoReserva> {
    cluster
        .nodo(nodo)
        .log()
        .replicado()
        .reserva(reserva)
        .map(|r| r.estado)
}
