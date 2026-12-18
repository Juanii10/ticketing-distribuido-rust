//! Lo que tiene que ofrecer un algoritmo de elección para que el simulador lo pueda correr.

use crate::accion::Accion;
use crate::evento::Evento;
use crate::prioridad::Prioridad;
use crate::tiempos::Tiempos;
use std::fmt::Display;

/// Un nodo de un algoritmo de elección, visto como máquina de estados: con el estado en que está
/// y el evento que le llega decide qué acciones toma.
pub trait Algoritmo {
    /// Mensajes que intercambian los nodos de este algoritmo.
    type Mensaje: Clone + Display;

    /// Nombre del algoritmo para los informes.
    const NOMBRE: &'static str;

    /// Crea el nodo `id` de un cluster con los nodos `ids`, que sigue a `lider` en la época
    /// `epoca`.
    fn nuevo(
        id: u32,
        ids: &[u32],
        prioridad: Prioridad,
        epoca: u64,
        lider: u32,
        tiempos: Tiempos,
    ) -> Self;

    /// Procesa un evento y devuelve las acciones a ejecutar.
    fn manejar(&mut self, evento: Evento<Self::Mensaje>) -> Vec<Accion<Self::Mensaje>>;

    /// Nombre del tipo de un mensaje, para contarlos por separado.
    fn tipo(mensaje: &Self::Mensaje) -> &'static str;
}
