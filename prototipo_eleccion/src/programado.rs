//! Entrada de la agenda del simulador.

use crate::que::Que;
use std::cmp::Ordering;

/// Algo que le pasa a un nodo en un instante de tiempo virtual. Se ordena por instante y, a igual
/// instante, por orden de llegada a la agenda, así la simulación es determinista.
#[derive(Clone, Debug)]
pub struct Programado<M> {
    /// Instante en microsegundos.
    pub tiempo: u64,
    /// Orden en que se agendó.
    pub orden: u64,
    /// Nodo al que le pasa.
    pub destino: u32,
    /// Qué le pasa.
    pub que: Que<M>,
}

impl<M> PartialEq for Programado<M> {
    fn eq(&self, otro: &Self) -> bool {
        self.tiempo == otro.tiempo && self.orden == otro.orden
    }
}

impl<M> Eq for Programado<M> {}

impl<M> PartialOrd for Programado<M> {
    fn partial_cmp(&self, otro: &Self) -> Option<Ordering> {
        Some(self.cmp(otro))
    }
}

impl<M> Ord for Programado<M> {
    /// Al revés que el orden natural: la agenda es un montículo de máximos y tiene que salir
    /// primero lo más temprano.
    fn cmp(&self, otro: &Self) -> Ordering {
        (otro.tiempo, otro.orden).cmp(&(self.tiempo, self.orden))
    }
}
