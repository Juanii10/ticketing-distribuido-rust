//! Lo que el líder sabe del log de una réplica. Vive solo en su memoria: un líder nuevo lo vuelve
//! a armar con las respuestas a sus primeros mensajes.

use crate::respuesta_nodo::RespuestaNodo;

/// Hasta dónde llegó una réplica, según lo que le fue contestando al líder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProgresoReplica {
    /// Secuencia de la primera entrada que hay que mandarle en el próximo `REPLICAR`.
    proxima: u64,
    /// Última secuencia hasta la que se sabe que su log es igual al del líder. Es la que cuenta
    /// para la mayoría.
    coincide: u64,
    /// Momento en que salió el `REPLICAR` del que todavía no llegó la respuesta, si hay uno.
    /// Mientras tanto no se le manda otro: así las respuestas llegan en el orden de los mensajes.
    enviado: Option<u64>,
    /// Momento en que salió el último `REPLICAR` que contestó. Se cuenta desde que salió el
    /// mensaje y no desde que llegó la respuesta: la réplica empieza a contar su espera cuando
    /// lo recibe, que es después.
    contacto: u64,
}

impl ProgresoReplica {
    /// Progreso inicial de una réplica cuando un nodo asume en `ahora` con el log hasta
    /// `ultima_seq`: supone que está al día, y todavía no sabe que coincida en nada. Si no está al
    /// día, sus respuestas lo corrigen.
    pub fn nuevo(ultima_seq: u64, ahora: u64) -> Self {
        ProgresoReplica {
            proxima: ultima_seq + 1,
            coincide: 0,
            enviado: None,
            contacto: ahora,
        }
    }

    /// Si hay un `REPLICAR` mandado del que todavía no llegó la respuesta.
    pub fn en_vuelo(&self) -> bool {
        self.enviado.is_some()
    }

    /// Anota que en `ahora` se le mandó un `REPLICAR` y se espera su respuesta.
    pub fn salio_mensaje(&mut self, ahora: u64) {
        self.enviado = Some(ahora);
    }

    /// Anota que el `REPLICAR` que se le había mandado ya se resolvió. `contesto` dice si llegó
    /// una respuesta o si venció la espera sin ninguna.
    pub fn volvio_mensaje(&mut self, contesto: bool) {
        if let Some(enviado) = self.enviado.take()
            && contesto
        {
            self.contacto = self.contacto.max(enviado);
        }
    }

    /// Momento en que salió el último `REPLICAR` que contestó, o el momento en que el líder
    /// asumió si todavía no contestó ninguno.
    pub fn contacto(&self) -> u64 {
        self.contacto
    }

    /// Secuencia de la primera entrada que hay que mandarle.
    pub fn proxima(&self) -> u64 {
        self.proxima
    }

    /// Última secuencia hasta la que su log es igual al del líder.
    pub fn coincide(&self) -> u64 {
        self.coincide
    }

    /// Anota lo que la réplica contestó a un `REPLICAR` cuya entrada anterior era `seq_anterior`.
    ///
    /// Con `OK` queda registrado hasta dónde coincide. Con `FALTA` el próximo mensaje sale desde
    /// la secuencia que pidió. Con `NO_COINCIDE` se retrocede una entrada: el próximo mensaje
    /// lleva como anterior a la que estaba antes de la que no coincidió.
    pub fn registrar(&mut self, seq_anterior: u64, respuesta: RespuestaNodo) {
        match respuesta {
            RespuestaNodo::Ok(seq) => {
                self.coincide = self.coincide.max(seq);
                self.proxima = self.coincide + 1;
            }
            RespuestaNodo::Falta(seq) => {
                self.proxima = seq.max(1);
                self.coincide = self.coincide.min(self.proxima - 1);
            }
            RespuestaNodo::NoCoincide => {
                self.proxima = seq_anterior.max(1);
                self.coincide = self.coincide.min(self.proxima - 1);
            }
            // no dicen nada del log de la réplica
            RespuestaNodo::EpocaVieja { .. } | RespuestaNodo::Acepto(_) => {}
        }
    }
}
