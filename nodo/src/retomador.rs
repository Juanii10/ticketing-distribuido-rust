//! Tarea que, en el líder, libera las reservas cuya duración se cumplió y sigue las compras que
//! quedaron a medio hacer: las que un cliente abandonó, las que esperaban a pagos o a mail, y
//! las que un líder anterior dejó sin terminar al caer. Es la que repite el `COMMIT` o el `ABORT`
//! de una compra ya decidida hasta que los dos servicios contestan.

use crate::direccion_actor::DireccionActor;
use crate::flujo_compra::FlujoCompra;
use nodo::estado_reserva::EstadoReserva;
use nodo::pedido::Pedido;
use nodo::reserva::Reserva;
use nodo::traza;
use std::sync::Arc;
use std::time::Duration;

/// Cada cuánto se revisan vencimientos y pendientes.
const PERIODO: Duration = Duration::from_secs(2);

/// Una vez por período le pide al actor las reservas vencidas y las compras a medias, libera las
/// primeras y sigue las segundas desde la fase en que el log dice que quedaron. Cuáles vencieron
/// lo dice el actor, que cuenta la duración de cada una con su reloj. En un nodo que no es líder
/// no devuelve ninguna: el estado lo mueve el líder.
///
/// Una compra que todavía está llevando la conexión de su cliente también aparece a medias en el
/// log, pero esa no se toca: ya tiene quien la siga, y seguirla dos veces solo repetiría los
/// mensajes. Si igual se cruzan, por ejemplo porque el cliente la repite justo cuando pasa la
/// revisión, no cambia nada: pagos y mail contestan lo mismo a un mensaje repetido, y de dos
/// pedidos para anotar el mismo paso el actor anota el primero.
pub async fn correr(id: u32, actor: DireccionActor, flujo: Arc<FlujoCompra>) {
    loop {
        tokio::time::sleep(PERIODO).await;
        let (vencidas, pendientes) = actor.por_retomar().await;
        for reserva in vencidas {
            avisar(id, &format!("la reserva {reserva} venció: la libero"));
            actor.pedido(Pedido::Vencer { reserva }).await;
        }
        if !pendientes.is_empty() {
            avisar(
                id,
                &format!(
                    "reviso las compras a medias: en el log hay {} sin terminar, {}",
                    pendientes.len(),
                    enumerar(&pendientes)
                ),
            );
        }
        for reserva in pendientes {
            if flujo.la_sigue_un_cliente(reserva) {
                avisar(
                    id,
                    &format!(
                        "la de la reserva {reserva} la está siguiendo la conexión de su cliente: no la toco"
                    ),
                );
                continue;
            }
            // se sigue una por vez, así que cuando le toca a una puede ser que ya haya terminado
            let Ok(datos) = actor.reserva(reserva).await else {
                continue;
            };
            avisar(id, &donde_quedo(reserva, &datos));
            if datos.estado.esta_pendiente() || datos.falta_terminar {
                flujo.continuar(reserva).await;
            }
        }
    }
}

/// Las reservas de una lista como se dicen: "la de la reserva 2", "las de las reservas 2, 4 y 6".
fn enumerar(reservas: &[u64]) -> String {
    let mut ids: Vec<String> = reservas.iter().map(u64::to_string).collect();
    match ids.pop() {
        None => String::new(),
        Some(ultima) if ids.is_empty() => format!("la de la reserva {ultima}"),
        Some(ultima) => format!("las de las reservas {} y {ultima}", ids.join(", ")),
    }
}

/// Qué tiene en el log la compra de la reserva `id` y desde dónde la sigue la revisión.
fn donde_quedo(id: u64, reserva: &Reserva) -> String {
    let sigo = format!(
        "sigo la de la reserva {id}: está en estado {}",
        reserva.estado
    );
    match reserva.estado {
        EstadoReserva::Preparando => format!(
            "{sigo}. En el log tiene el PREPARAR y todavía no la decisión, así que vuelvo a la fase 1: PREPARE a pagos y a mail a la vez"
        ),
        EstadoReserva::Confirmada if reserva.falta_terminar => format!(
            "{sigo}. En el log tiene el CONFIRMAR y todavía no el TERMINAR, así que vuelvo a la fase 2: COMMIT a pagos y, cuando cobre, a mail"
        ),
        EstadoReserva::Cancelada(_) if reserva.falta_terminar => format!(
            "{sigo}. En el log tiene el ABORTAR y todavía no el TERMINAR, así que vuelvo a la fase 2: ABORT a pagos y después a mail"
        ),
        _ => format!("la de la reserva {id} ya terminó mientras seguía las otras: no hago nada"),
    }
}

/// Deja escrito lo que va a hacer la revisión. Con la traza prendida va en la traza, con la hora,
/// para que se vea de dónde salen los mensajes que la revisión manda a pagos y a mail.
fn avisar(id: u32, texto: &str) {
    if traza::activa() {
        traza::paso(texto);
    } else {
        println!("[nodo {id}] {texto}");
    }
}
