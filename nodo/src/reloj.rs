//! El reloj del nodo: una tarea que le avisa al actor, cada tanto, que pasó un rato. La máquina
//! de estados no mira ningún reloj; con cada aviso controla si toca un latido o si venció una
//! espera.

use crate::direccion_actor::DireccionActor;
use std::time::Duration;
use tokio::time::{MissedTickBehavior, interval};

/// Le manda un tic al actor cada `periodo`.
pub async fn correr(periodo: Duration, actor: DireccionActor) {
    let mut intervalo = interval(periodo);
    // si el proceso estuvo detenido no hace falta recuperar los tics que no salieron
    intervalo.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        intervalo.tick().await;
        actor.tic();
    }
}
