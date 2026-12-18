//! Qué es un nodo en cada momento. El rol es local: dice cómo reacciona este nodo a cada evento.
//! Quién es el coordinador del cluster es otra cosa, y lo decide la elección.

use crate::liderazgo::Liderazgo;
use std::collections::BTreeSet;

/// Rol de un nodo. Siempre tiene uno de los cuatro.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Rol {
    /// Sigue a un coordinador: recibe sus `REPLICAR`, anota y aplica lo confirmado, y controla
    /// que sigan llegando.
    Replica {
        /// Momento del último `REPLICAR` que recibió del coordinador, con entradas o sin ellas.
        ultimo_contacto: u64,
    },
    /// Se postuló con una época nueva: mandó `ELECTION` a todos y espera las respuestas.
    Candidato {
        /// Quiénes lo aceptaron en esta elección, sin contarse a sí mismo.
        aceptaron: BTreeSet<u32>,
        /// De quiénes todavía no se sabe la respuesta.
        faltan: BTreeSet<u32>,
        /// Momento en que deja de esperar las respuestas que faltan.
        vence: u64,
    },
    /// No tiene coordinador. Sabe que otro lleva la elección, o acaba de arrancar, y espera el
    /// `COORDINATOR` de quien gane.
    EsperandoCoordinador {
        /// Momento en que se postula él si nadie se anunció.
        vence: u64,
    },
    /// Es el coordinador: decide las entradas, las replica, manda los latidos y atiende a los
    /// clientes.
    Lider(Liderazgo),
}

impl Rol {
    /// Nombre del rol, para la traza y los avisos.
    pub fn nombre(&self) -> &'static str {
        match self {
            Rol::Replica { .. } => "réplica",
            Rol::Candidato { .. } => "candidato",
            Rol::EsperandoCoordinador { .. } => "esperando coordinador",
            Rol::Lider(_) => "líder",
        }
    }
}
