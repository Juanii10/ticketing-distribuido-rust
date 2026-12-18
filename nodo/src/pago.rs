//! Datos de la compra de una reserva, tal como los mandó el cliente en `COMPRAR`.

/// Identificación de la compra, cuánto se cobra y a quién se le manda la entrada.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pago {
    /// Id que el cliente eligió para la compra. Con él la reconocen pagos y mail cuando un
    /// mensaje se repite.
    pub operacion_id: String,
    /// Dirección a la que se mandan las entradas.
    pub email: String,
    /// Monto en centavos.
    pub monto: u64,
}
