//! La dirección del actor del nodo: lo que tiene cada tarea para hablarle. Se copia libremente,
//! porque lo único que guarda es el extremo de envío del buzón.

use crate::correo::Correo;
use nodo::comando::Comando;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::pedido::Pedido;
use nodo::reserva::Reserva;
use nodo::respuesta::Respuesta;
use nodo::respuesta_nodo::RespuestaNodo;
use tokio::sync::{mpsc, oneshot};

/// Extremo de envío del buzón del actor.
#[derive(Clone)]
pub struct DireccionActor {
    /// El buzón. No tiene tope: cada tarea deja un mensaje y espera la respuesta antes de dejar
    /// otro, así que nunca hay más mensajes en espera que tareas.
    buzon: mpsc::UnboundedSender<Correo>,
}

impl DireccionActor {
    /// Dirección del actor que lee del otro extremo de `buzon`.
    pub fn nueva(buzon: mpsc::UnboundedSender<Correo>) -> Self {
        DireccionActor { buzon }
    }

    /// Deja en el buzón el mensaje que arma `armar` con el canal de respuesta y espera lo que el
    /// actor conteste. `None` si el actor ya no está o no contestó.
    async fn consultar<T>(&self, armar: impl FnOnce(oneshot::Sender<T>) -> Correo) -> Option<T> {
        let (responder, respuesta) = oneshot::channel();
        self.buzon.send(armar(responder)).ok()?;
        respuesta.await.ok()
    }

    /// Avisa que pasó un rato.
    pub fn tic(&self) {
        let _ = self.buzon.send(Correo::Tic);
    }

    /// Entrega un mensaje de otro nodo y devuelve lo que hay que contestarle. `None` si no hay
    /// respuesta: la conexión con ese nodo se cierra y para él es como si no hubiera llegado.
    pub async fn mensaje(&self, mensaje: MensajeNodo) -> Option<RespuestaNodo> {
        self.consultar(|responder| Correo::Mensaje { mensaje, responder })
            .await
    }

    /// Avisa cómo se resolvió un mensaje que este nodo le había mandado al nodo `de`.
    pub fn respuesta(&self, de: u32, mensaje: MensajeNodo, respuesta: Option<RespuestaNodo>) {
        let _ = self.buzon.send(Correo::Respuesta {
            de,
            mensaje,
            respuesta,
        });
    }

    /// Entrega un comando de un cliente y devuelve la respuesta.
    pub async fn comando(&self, comando: Comando) -> Respuesta {
        self.consultar(|responder| Correo::Comando { comando, responder })
            .await
            .unwrap_or(Respuesta::NoLider(None))
    }

    /// Pide una escritura del propio nodo y devuelve la respuesta.
    pub async fn pedido(&self, pedido: Pedido) -> Respuesta {
        self.consultar(|responder| Correo::Pedido { pedido, responder })
            .await
            .unwrap_or(Respuesta::NoLider(None))
    }

    /// Cómo está la reserva `id`, o la respuesta para el cliente si este nodo no atiende o la
    /// reserva no existe.
    pub async fn reserva(&self, id: u64) -> Result<Reserva, Respuesta> {
        self.consultar(|responder| Correo::Reserva { id, responder })
            .await
            .unwrap_or(Err(Respuesta::NoLider(None)))
    }

    /// Las reservas vencidas y las compras a medio hacer, si este nodo atiende.
    pub async fn por_retomar(&self) -> (Vec<u64>, Vec<u64>) {
        self.consultar(|responder| Correo::PorRetomar { responder })
            .await
            .unwrap_or_default()
    }
}
