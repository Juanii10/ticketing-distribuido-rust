//! Contrato común de las distintas estrategias de inventario compartido.
use crate::asiento_id::AsientoId;
use crate::error_inventario::ErrorInventario;
use crate::reserva_id::ReservaId;

/// Operaciones de inventario que pueden usarse desde varios hilos a la vez.
///
/// Todas reciben `&self`: cada implementación decide cómo protege su estado interno.
/// `Send + Sync` permite compartir el almacén entre hilos.
pub trait AlmacenInventario: Send + Sync {
    /// Sugiere `cantidad` asientos libres sin reservarlos.
    fn sugerir(&self, cantidad: usize) -> Option<Vec<AsientoId>>;

    /// Reserva todos los asientos pedidos o ninguno.
    fn reservar(&self, reserva: ReservaId, asientos: &[AsientoId]) -> Result<(), ErrorInventario>;

    /// Confirma la compra de una reserva: sus asientos pasan a vendidos.
    fn confirmar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario>;

    /// Cancela una reserva: sus asientos vuelven a quedar libres.
    fn liberar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario>;

    /// Cantidad de asientos libres en este momento.
    fn libres(&self) -> usize;
}
