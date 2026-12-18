//! Una escritura que espera su turno en el líder.

use crate::pedido::Pedido;

/// Pedido de escritura que llegó mientras el líder resolvía otro.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PedidoEnCola {
    /// Número con el que entró, para contestarle.
    pub id: u64,
    /// La escritura pedida.
    pub pedido: Pedido,
    /// Momento en que llegó.
    pub desde: u64,
}
