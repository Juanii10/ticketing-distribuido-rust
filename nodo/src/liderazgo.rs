//! Lo que un nodo guarda mientras es líder. Vive solo en su memoria y se arma de nuevo cada vez
//! que asume: nada de esto es una promesa, y si el líder cae se pierde sin romper nada.

use crate::escritura_pendiente::EscrituraPendiente;
use crate::pedido_en_cola::PedidoEnCola;
use crate::progreso_replica::ProgresoReplica;
use std::collections::{BTreeMap, VecDeque};

/// Estado propio del líder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Liderazgo {
    /// Hasta dónde llegó cada réplica y cuándo contestó por última vez, por id.
    pub(crate) progreso: BTreeMap<u32, ProgresoReplica>,
    /// Momento del último latido que mandó.
    pub(crate) ultimo_latido: u64,
    /// Secuencia de la entrada vacía que anotó al asumir. Hasta que no se confirma, no atiende.
    pub(crate) seq_propia: u64,
    /// Entrada que anotó y espera que confirme una mayoría, si hay.
    pub(crate) pendiente: Option<EscrituraPendiente>,
    /// Escrituras que esperan su turno, en orden de llegada.
    pub(crate) cola: VecDeque<PedidoEnCola>,
    /// La cuenta del vencimiento de cada reserva que sigue solo reservada: el momento de su
    /// reloj en que se cumple la duración, por id de reserva. No está en el log: el líder que
    /// sigue la arma de nuevo y cuenta la duración entera desde que empieza a atender.
    pub(crate) vencimientos: BTreeMap<u64, u64>,
}

impl Liderazgo {
    /// Estado de un nodo que asume en `ahora` con el log hasta `ultima_seq` y las réplicas
    /// `replicas`. La entrada que sigue en el log es la vacía que anota al asumir, y es la que
    /// queda en curso.
    pub fn nuevo(replicas: impl Iterator<Item = u32>, ultima_seq: u64, ahora: u64) -> Self {
        Liderazgo {
            progreso: replicas
                .map(|id| (id, ProgresoReplica::nuevo(ultima_seq, ahora)))
                .collect(),
            ultimo_latido: ahora,
            seq_propia: ultima_seq + 1,
            pendiente: Some(EscrituraPendiente {
                seq: ultima_seq + 1,
                id: None,
                desde: ahora,
            }),
            cola: VecDeque::new(),
            vencimientos: BTreeMap::new(),
        }
    }

    /// Empieza a contar la duración de una reserva: se cumple en el momento `vence` de su reloj.
    /// Si ya la estaba contando, la cuenta empieza de nuevo.
    pub fn contar(&mut self, reserva: u64, vence: u64) {
        self.vencimientos.insert(reserva, vence);
    }

    /// Deja de contar una reserva que ya no está solo reservada: se compró o se liberó.
    pub fn dejar_de_contar(&mut self, reserva: u64) {
        self.vencimientos.remove(&reserva);
    }

    /// Si en `ahora` ya se cumplió la duración de la reserva. De una que no está contando dice
    /// que no.
    pub fn vencida(&self, reserva: u64, ahora: u64) -> bool {
        self.vencimientos
            .get(&reserva)
            .is_some_and(|vence| *vence <= ahora)
    }

    /// Las reservas cuya duración ya se cumplió en `ahora`, en orden de id.
    pub fn vencidas(&self, ahora: u64) -> Vec<u64> {
        self.vencimientos
            .iter()
            .filter(|(_, vence)| **vence <= ahora)
            .map(|(reserva, _)| *reserva)
            .collect()
    }

    /// Hasta qué secuencia el log está en una mayoría de los nodos, si para eso hace falta que
    /// coincidan `necesarias` réplicas además del líder, cuyo log llega hasta `ultima_seq`.
    /// Es la secuencia más alta que tienen al menos `necesarias` réplicas.
    pub fn en_mayoria(&self, necesarias: usize, ultima_seq: u64) -> u64 {
        if necesarias == 0 {
            return ultima_seq;
        }
        let mut coinciden: Vec<u64> = self
            .progreso
            .values()
            .map(ProgresoReplica::coincide)
            .collect();
        coinciden.sort_unstable_by(|a, b| b.cmp(a));
        coinciden.get(necesarias - 1).copied().unwrap_or(0)
    }

    /// Las réplicas cuyo log coincide con el del líder al menos hasta `seq`, dichas como en la
    /// traza: "la réplica 2" o "las réplicas 1, 3 y 4".
    pub fn replicas_hasta(&self, seq: u64) -> String {
        let mut ids: Vec<String> = self
            .progreso
            .iter()
            .filter(|(_, progreso)| progreso.coincide() >= seq)
            .map(|(id, _)| id.to_string())
            .collect();
        match ids.pop() {
            None => "ninguna réplica".to_string(),
            Some(ultima) if ids.is_empty() => format!("la réplica {ultima}"),
            Some(ultima) => format!("las réplicas {} y {ultima}", ids.join(", ")),
        }
    }

    /// Si en `ahora` el líder sigue teniendo una mayoría: `necesarias` réplicas contestaron un
    /// mensaje que salió hace menos que `umbral`. Cuando deja de valer, el líder se baja: un
    /// líder que quedó aislado deja de contestar a lo sumo un umbral después, y eso le pone un
    /// límite a lo vieja que puede ser una lectura.
    pub fn con_mayoria(&self, necesarias: usize, ahora: u64, umbral: u64) -> bool {
        let recientes = self
            .progreso
            .values()
            .filter(|progreso| ahora.saturating_sub(progreso.contacto()) <= umbral)
            .count();
        recientes >= necesarias
    }
}
