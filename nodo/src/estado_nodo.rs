//! La máquina de estados de un nodo del cluster. Con el estado en que está y el evento que le
//! llega decide qué acciones toma.
//!
//! No tiene red, disco ni reloj. Cada evento trae el momento en que ocurre, y las acciones (anotar
//! en disco, mandar un mensaje, contestar) las ejecuta quien la corre, en orden. Por eso las
//! reglas del protocolo se pueden probar entregando los mensajes en el orden que el test decida.
//!
//! El estado es de un solo dueño y se procesa un evento por vez, así que acá no hay nada que
//! sincronizar. Lo que coordina a los nodos entre sí son los mensajes, la mayoría y las épocas.

use crate::accion::Accion;
use crate::comando::Comando;
use crate::config::Config;
use crate::decision::Decision;
use crate::escritura_pendiente::EscrituraPendiente;
use crate::estrategia_sincronizacion::EstrategiaSincronizacion;
use crate::evento_nodo::EventoNodo;
use crate::instante::Instante;
use crate::liderazgo::Liderazgo;
use crate::log_nodo::LogNodo;
use crate::mensaje_nodo::MensajeNodo;
use crate::operacion::Operacion;
use crate::pedido::Pedido;
use crate::pedido_en_cola::PedidoEnCola;
use crate::prioridad::Prioridad;
use crate::recepcion::Recepcion;
use crate::reserva::Reserva;
use crate::respuesta::Respuesta;
use crate::respuesta_nodo::RespuestaNodo;
use crate::resumen_evento::ResumenEvento;
use crate::rol::Rol;
use crate::traza;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

/// Estado de un nodo: su log, su rol y a quién reconoce como coordinador.
pub struct EstadoNodo {
    /// Configuración con la que arrancó: su id, la lista fija de nodos y los tiempos.
    config: Arc<Config>,
    /// Ids de todos los nodos del cluster, incluido este, ordenados.
    ids: Vec<u32>,
    /// El log, la época y el estado de ventas con lo confirmado aplicado.
    log: LogNodo,
    /// Nodo al que reconoce como coordinador en su época, si hay. Puede ser él mismo.
    coordinador: Option<u32>,
    /// Qué es este nodo ahora.
    rol: Rol,
    /// Momento del último evento que procesó. Si entre dos eventos pasa más que el umbral es
    /// que el proceso estuvo detenido, porque los tics llegan mucho más seguido.
    ultimo_evento: u64,
}

impl EstadoNodo {
    /// Estado de un nodo que arranca en `ahora` con el log que recuperó del disco. Empieza
    /// esperando un coordinador: si en un umbral nadie se anuncia, se postula.
    pub fn nuevo(config: Arc<Config>, log: LogNodo, ahora: Instante) -> Self {
        let mut ids: Vec<u32> = config.nodos.iter().map(|nodo| nodo.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let vence = ahora.ms + config.latido_ms * u64::from(config.latidos_perdidos);
        EstadoNodo {
            config,
            ids,
            log,
            coordinador: None,
            rol: Rol::EsperandoCoordinador { vence },
            ultimo_evento: ahora.ms,
        }
    }

    /// Id de este nodo.
    pub fn id(&self) -> u32 {
        self.config.id
    }

    /// El log del nodo, con su época y el estado de ventas.
    pub fn log(&self) -> &LogNodo {
        &self.log
    }

    /// Rol actual.
    pub fn rol(&self) -> &Rol {
        &self.rol
    }

    /// Nodo al que reconoce como coordinador, si hay.
    pub fn coordinador(&self) -> Option<u32> {
        self.coordinador
    }

    /// Si este nodo es el líder.
    pub fn es_lider(&self) -> bool {
        matches!(self.rol, Rol::Lider(_))
    }

    /// Si este nodo atiende a los clientes: es el líder y ya confirmó la entrada vacía que anotó
    /// al asumir. Antes de eso puede tener entradas del líder anterior sin aplicar, y contestaría
    /// con un estado al que le falta algo.
    pub fn atiende(&self) -> bool {
        match &self.rol {
            Rol::Lider(liderazgo) => self.log.confirmado() >= liderazgo.seq_propia,
            _ => false,
        }
    }

    /// La reserva `id` tal como está confirmada, para quien lleva adelante su compra. Solo la da
    /// el nodo que atiende: los demás contestan `NO_LIDER`, y una reserva que no existe se
    /// rechaza.
    pub fn reserva_en_curso(&self, id: u64) -> Result<Reserva, Respuesta> {
        if !self.atiende() {
            return Err(self.no_lider());
        }
        self.log
            .replicado()
            .reserva(id)
            .cloned()
            .ok_or_else(|| Respuesta::Rechazado(format!("reserva {id} inexistente")))
    }

    /// Lo que el nodo que atiende tiene que mover por su cuenta: las reservas cuya duración ya
    /// se cumplió en `ahora`, según su propia cuenta, y las compras que quedaron a medio hacer.
    /// En un nodo que no atiende no hay nada, porque el estado lo mueve el líder.
    pub fn por_retomar(&self, ahora: Instante) -> (Vec<u64>, Vec<u64>) {
        let Rol::Lider(liderazgo) = &self.rol else {
            return (Vec::new(), Vec::new());
        };
        if !self.atiende() {
            return (Vec::new(), Vec::new());
        }
        (
            liderazgo.vencidas(ahora.ms),
            self.log.replicado().pendientes(),
        )
    }

    /// Procesa un evento que ocurre en `ahora` y devuelve las acciones que hay que ejecutar, en
    /// orden.
    pub fn manejar(&mut self, ahora: Instante, evento: EventoNodo) -> Vec<Accion> {
        let mut acciones = Vec::new();
        self.controlar_pausa(ahora, &mut acciones);
        match evento {
            EventoNodo::Tic => self.tic(ahora, &mut acciones),
            EventoNodo::Mensaje(mensaje) => self.recibir_mensaje(ahora, mensaje, &mut acciones),
            EventoNodo::Respuesta {
                de,
                mensaje,
                respuesta,
            } => self.recibir_respuesta(ahora, de, &mensaje, respuesta, &mut acciones),
            EventoNodo::Comando { id, comando } => {
                self.atender_comando(ahora, id, &comando, &mut acciones)
            }
            EventoNodo::Pedido { id, pedido } => {
                self.atender_pedido(ahora, id, pedido, &mut acciones)
            }
        }
        acciones
    }

    /// Tiempo sin noticias a partir del cual se da algo por caído: tantos períodos de latido
    /// como latidos perdidos se toleran.
    fn umbral(&self) -> u64 {
        self.config.latido_ms * u64::from(self.config.latidos_perdidos)
    }

    /// Cuánto espera un nodo el `COORDINATOR` de otro antes de postularse él. Es el doble del
    /// umbral: quien lleva la elección puede necesitar un umbral entero para juntar respuestas.
    fn espera_coordinador(&self) -> u64 {
        2 * self.umbral()
    }

    /// Entradas como máximo por `REPLICAR`.
    fn lote(&self) -> usize {
        match self.config.sincronizacion {
            EstrategiaSincronizacion::UnoPorUno => 1,
            EstrategiaSincronizacion::Lote(cantidad) => cantidad,
        }
    }

    /// Ids de los demás nodos del cluster.
    fn otros(&self) -> Vec<u32> {
        self.ids
            .iter()
            .copied()
            .filter(|id| *id != self.config.id)
            .collect()
    }

    /// Prioridad de este nodo en una elección: qué tan completo tiene el log, y su id.
    fn prioridad(&self) -> Prioridad {
        let seq_ultima = self.log.ultima_seq();
        Prioridad {
            epoca_ultima: self.log.epoca_de(seq_ultima).unwrap_or(0),
            seq_ultima,
            id: self.config.id,
        }
    }

    /// Época con la que este nodo se postularía: la ronda siguiente a la de su época actual,
    /// por la cantidad de nodos, más su posición en la lista. Es mayor que la actual y ningún
    /// otro nodo puede usar la misma, así que en cada época hay a lo sumo un líder.
    fn epoca_siguiente(&self) -> u64 {
        let nodos = self.ids.len().max(1) as u64;
        let posicion = self
            .ids
            .iter()
            .position(|id| *id == self.config.id)
            .unwrap_or(0) as u64;
        (self.log.epoca() / nodos + 1) * nodos + posicion
    }

    /// Si pasó más que el umbral desde el evento anterior, el proceso estuvo detenido y lo que
    /// este nodo cree de los demás es viejo. Una réplica no cuenta ese tiempo contra el
    /// coordinador: sus latidos no faltaron, no se pudieron leer. Un líder no necesita nada
    /// especial: las respuestas que tenía quedaron viejas, y deja de serlo cuando lo controla.
    fn controlar_pausa(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        let umbral = self.umbral();
        let detenido = ahora.ms.saturating_sub(self.ultimo_evento);
        self.ultimo_evento = ahora.ms;
        if detenido <= umbral {
            return;
        }
        avisar(
            acciones,
            format!(
                "estuve detenido {detenido} ms: no doy a nadie por caído hasta que pase un umbral"
            ),
        );
        match &mut self.rol {
            Rol::Replica { ultimo_contacto } => *ultimo_contacto = ahora.ms,
            Rol::Candidato { vence, .. } | Rol::EsperandoCoordinador { vence } => {
                *vence = (*vence).max(ahora.ms + umbral)
            }
            Rol::Lider(_) => {}
        }
    }

    /// Pasó un rato: según el rol, mira si venció alguna espera o si toca un latido.
    fn tic(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        match self.rol {
            Rol::Replica { ultimo_contacto } => {
                if ahora.ms.saturating_sub(ultimo_contacto) > self.umbral() {
                    if let Some(coordinador) = self.coordinador {
                        avisar(
                            acciones,
                            format!("el nodo {coordinador} dejó de latir: lo doy por caído"),
                        );
                    }
                    self.postularse(ahora, acciones);
                }
            }
            Rol::Candidato { vence, .. } => {
                if ahora.ms >= vence {
                    traza!("venció la espera de las respuestas a mi ELECTION");
                    self.cerrar_eleccion(ahora, acciones);
                }
            }
            Rol::EsperandoCoordinador { vence } => {
                if ahora.ms >= vence {
                    self.postularse(ahora, acciones);
                }
            }
            Rol::Lider(_) => self.tic_lider(ahora, acciones),
        }
    }

    /// En el líder: si pasó el umbral sin que le conteste una mayoría, deja de serlo. Los que
    /// esperaban una respuesta la reciben ahí.
    fn controlar_mayoria(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        let necesarias = self.config.confirmaciones_necesarias();
        let umbral = self.umbral();
        let Rol::Lider(liderazgo) = &self.rol else {
            return;
        };
        if liderazgo.con_mayoria(necesarias, ahora.ms, umbral) {
            return;
        }
        let en_duda = match &liderazgo.pendiente {
            Some(pendiente) => format!(
                ". La seq {} está en mi log y en {}: no llega a una mayoría y queda anotada, sin confirmar",
                pendiente.seq,
                liderazgo.replicas_hasta(pendiente.seq)
            ),
            None => String::new(),
        };
        avisar(
            acciones,
            format!("pasó el umbral sin que me conteste una mayoría: dejo de ser líder{en_duda}"),
        );
        self.esperar_coordinador(ahora, acciones);
    }

    /// En el líder: controla que siga teniendo una mayoría, contesta `SIN_QUORUM` a quien esperó
    /// de más y, si toca, manda el latido.
    fn tic_lider(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        self.controlar_mayoria(ahora, acciones);
        let umbral = self.umbral();
        let sin_confirmar = self.log.confirmado() < self.log.ultima_seq();
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return;
        };
        if let Some(pendiente) = &mut liderazgo.pendiente
            && ahora.ms.saturating_sub(pendiente.desde) > umbral
            && let Some(id) = pendiente.id.take()
        {
            traza!(
                "venció la espera y la seq {} no juntó la mayoría: queda anotada, le contesto SIN_QUORUM al cliente y la sigo mandando",
                pendiente.seq
            );
            acciones.push(Accion::Responder {
                id,
                respuesta: Respuesta::SinQuorum,
            });
        }
        if sin_confirmar {
            // no se decide nada encima de una entrada sin confirmar: los que esperan detrás
            // tampoco pueden avanzar
            let (vencidos, siguen): (VecDeque<PedidoEnCola>, VecDeque<PedidoEnCola>) =
                std::mem::take(&mut liderazgo.cola)
                    .into_iter()
                    .partition(|en_cola| ahora.ms.saturating_sub(en_cola.desde) > umbral);
            liderazgo.cola = siguen;
            for en_cola in vencidos {
                acciones.push(Accion::Responder {
                    id: en_cola.id,
                    respuesta: Respuesta::SinQuorum,
                });
            }
        }
        if ahora.ms.saturating_sub(liderazgo.ultimo_latido) >= self.config.latido_ms {
            liderazgo.ultimo_latido = ahora.ms;
            for replica in self.otros() {
                self.enviar_replicar(replica, ahora, acciones);
            }
        }
    }

    /// Le manda a una réplica un `REPLICAR` con lo que le falta desde su próxima secuencia: sin
    /// entradas si está al día, que es el latido. No manda nada si todavía espera la respuesta
    /// del anterior.
    fn enviar_replicar(&mut self, a: u32, ahora: Instante, acciones: &mut Vec<Accion>) {
        let lote = self.lote();
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return;
        };
        let Some(progreso) = liderazgo.progreso.get_mut(&a) else {
            return;
        };
        if progreso.en_vuelo() {
            return;
        }
        let proxima = progreso.proxima().min(self.log.ultima_seq() + 1);
        let seq_anterior = proxima - 1;
        let Some(epoca_anterior) = self.log.epoca_de(seq_anterior) else {
            return;
        };
        let entradas: Vec<(u64, Operacion)> = self
            .log
            .desde(proxima, lote)
            .iter()
            .map(|entrada| (entrada.epoca, entrada.operacion.clone()))
            .collect();
        if !entradas.is_empty() {
            traza!(
                "mando REPLICAR al nodo {a}: {} entradas desde la seq {proxima}, anterior seq {seq_anterior} de la época {epoca_anterior}, confirmado hasta la {}",
                entradas.len(),
                self.log.confirmado()
            );
        }
        progreso.salio_mensaje(ahora.ms);
        acciones.push(Accion::Enviar {
            a,
            mensaje: MensajeNodo::Replicar {
                id: self.config.id,
                epoca: self.log.epoca(),
                seq_anterior,
                epoca_anterior,
                confirmado: self.log.confirmado(),
                entradas,
            },
        });
    }

    /// Llegó un mensaje de otro nodo. Primero la regla general de las épocas: a uno de una época
    /// anterior se le contesta `EPOCA_VIEJA` y nada más; una época mayor se adopta. Después, la
    /// regla de ese mensaje.
    fn recibir_mensaje(
        &mut self,
        ahora: Instante,
        mensaje: MensajeNodo,
        acciones: &mut Vec<Accion>,
    ) {
        if mensaje.epoca() < self.log.epoca() {
            traza!(
                "llega un mensaje del nodo {} de la época {}, anterior a la mía: contesto EPOCA_VIEJA {}",
                mensaje.id(),
                mensaje.epoca(),
                self.log.epoca()
            );
            acciones.push(Accion::ContestarNodo(RespuestaNodo::EpocaVieja {
                epoca: self.log.epoca(),
                coordinador: self.coordinador,
            }));
            return;
        }
        self.adoptar_epoca(ahora, mensaje.epoca(), acciones);
        match mensaje {
            MensajeNodo::Replicar {
                id,
                seq_anterior,
                epoca_anterior,
                confirmado,
                entradas,
                ..
            } => {
                self.seguir(id, ahora, acciones);
                self.recibir_replicar(
                    id,
                    seq_anterior,
                    epoca_anterior,
                    confirmado,
                    &entradas,
                    acciones,
                );
            }
            MensajeNodo::Election {
                id,
                epoca,
                epoca_ultima,
                seq_ultima,
            } => {
                let suya = Prioridad {
                    epoca_ultima,
                    seq_ultima,
                    id,
                };
                self.recibir_election(ahora, epoca, suya, acciones);
            }
            MensajeNodo::Coordinator { id, epoca } => {
                self.seguir(id, ahora, acciones);
                acciones.push(Accion::ContestarNodo(RespuestaNodo::Ok(epoca)));
            }
        }
    }

    /// Adopta una época mayor a la propia, si lo es: la anota en disco antes de cualquier otra
    /// cosa y deja de seguir, de postularse o de liderar en la época anterior.
    fn adoptar_epoca(&mut self, ahora: Instante, epoca: u64, acciones: &mut Vec<Accion>) {
        let Some(linea) = self.log.adoptar_epoca(epoca) else {
            return;
        };
        traza!("veo la época {epoca}, mayor que la mía: la adopto y la anoto en disco");
        acciones.push(Accion::Anotar {
            lineas: vec![linea],
            esperar_disco: true,
        });
        if self.es_lider() {
            avisar(
                acciones,
                format!("hay una época {epoca}, mayor que la mía: dejo de ser líder"),
            );
        }
        self.esperar_coordinador(ahora, acciones);
    }

    /// Lo que hace una réplica con un `REPLICAR` del coordinador de su época, sea el latido, una
    /// escritura o la puesta al día: controla la entrada anterior, anota las entradas, contesta
    /// cuando están en disco y aplica hasta donde el líder avisa que está confirmado, sin pasar
    /// de lo que verificó contra él.
    fn recibir_replicar(
        &mut self,
        lider: u32,
        seq_anterior: u64,
        epoca_anterior: u64,
        confirmado: u64,
        entradas: &[(u64, Operacion)],
        acciones: &mut Vec<Accion>,
    ) {
        let ultima = self.log.ultima_seq();
        match self.log.recibir(seq_anterior, epoca_anterior, entradas) {
            Recepcion::Falta(seq) => {
                traza!(
                    "llega REPLICAR del nodo {lider} con anterior seq {seq_anterior}, que no tengo: contesto FALTA {seq}"
                );
                acciones.push(Accion::ContestarNodo(RespuestaNodo::Falta(seq)));
            }
            Recepcion::NoCoincide => {
                traza!(
                    "llega REPLICAR del nodo {lider}: su seq {seq_anterior} es de la época {epoca_anterior} y la mía es de otra. Contesto NO_COINCIDE"
                );
                acciones.push(Accion::ContestarNodo(RespuestaNodo::NoCoincide));
            }
            Recepcion::Conflicto(seq) => acciones.push(Accion::Detener(format!(
                "el nodo {lider} manda otra entrada en la seq {seq}, que acá ya está confirmada"
            ))),
            Recepcion::Aceptado { hasta, lineas } => {
                if !lineas.is_empty() {
                    // las anotadas son las últimas del mensaje: las de antes ya estaban iguales
                    let primera = hasta + 1 - lineas.len() as u64;
                    if primera <= ultima {
                        traza!(
                            "llega REPLICAR del nodo {lider}: desde la seq {primera} tengo anotadas entradas sin confirmar que no son las suyas. Las descarto"
                        );
                    }
                    traza!(
                        "llega REPLICAR del nodo {lider}: mi seq {seq_anterior} coincide. Anoto {} entradas, hasta la seq {hasta}, y espero al disco. No las aplico",
                        lineas.len()
                    );
                    acciones.push(Accion::Anotar {
                        lineas,
                        esperar_disco: true,
                    });
                    traza!("contesto OK {hasta}");
                }
                acciones.push(Accion::ContestarNodo(RespuestaNodo::Ok(hasta)));
                let antes = self.log.confirmado();
                if self.confirmar(confirmado.min(hasta), acciones) && self.log.confirmado() > antes
                {
                    traza!(
                        "el líder avisa que está confirmado hasta la seq {confirmado}: anoto COMMIT {} y aplico",
                        self.log.confirmado()
                    );
                }
            }
        }
    }

    /// Da por confirmado hasta `seq`: aplica lo que faltaba y deja el registro de commit, que no
    /// espera al disco porque si se pierde el líder lo vuelve a avisar. Si una entrada confirmada
    /// no se puede aplicar, detiene el nodo y devuelve `false`.
    fn confirmar(&mut self, seq: u64, acciones: &mut Vec<Accion>) -> bool {
        match self.log.confirmar_hasta(seq) {
            Ok(Some(linea)) => {
                acciones.push(Accion::Anotar {
                    lineas: vec![linea],
                    esperar_disco: false,
                });
                true
            }
            Ok(None) => true,
            Err(error) => {
                acciones.push(Accion::Detener(format!(
                    "la seq {} está confirmada y no se puede aplicar: {error}",
                    self.log.confirmado() + 1
                )));
                false
            }
        }
    }

    /// Llegó el `ELECTION` de un nodo que se postula con la época `epoca`, ya adoptada. Es el
    /// Bully: si quien se postula tiene más prioridad, lo acepta y espera su `COORDINATOR`; si
    /// no, le contesta `OK` y sigue la elección él, con una época mayor.
    fn recibir_election(
        &mut self,
        ahora: Instante,
        epoca: u64,
        suya: Prioridad,
        acciones: &mut Vec<Accion>,
    ) {
        if self.coordinador == Some(suya.id) {
            // ya lo sigo en esta época: es un ELECTION repetido
            acciones.push(Accion::ContestarNodo(RespuestaNodo::Acepto(epoca)));
            return;
        }
        let mia = self.prioridad();
        if suya > mia {
            traza!(
                "llega ELECTION del nodo {} con la época {epoca}: tiene más prioridad que yo (su última entrada es la seq {} de la época {}). Contesto ACEPTO y espero su COORDINATOR",
                suya.id,
                suya.seq_ultima,
                suya.epoca_ultima
            );
            self.esperar_coordinador(ahora, acciones);
            acciones.push(Accion::ContestarNodo(RespuestaNodo::Acepto(epoca)));
        } else {
            traza!(
                "llega ELECTION del nodo {} con la época {epoca}: tengo más prioridad yo (mi última entrada es la seq {} de la época {}). Contesto OK y me postulo",
                suya.id,
                mia.seq_ultima,
                mia.epoca_ultima
            );
            acciones.push(Accion::ContestarNodo(RespuestaNodo::Ok(epoca)));
            self.postularse(ahora, acciones);
        }
    }

    /// Se resolvió un mensaje que este nodo había mandado. Una respuesta `EPOCA_VIEJA` con una
    /// época mayor vale siempre. El resto solo si el mensaje era de la época actual: lo que se
    /// contestó a un mensaje de una época anterior ya no dice nada.
    fn recibir_respuesta(
        &mut self,
        ahora: Instante,
        de: u32,
        mensaje: &MensajeNodo,
        respuesta: Option<RespuestaNodo>,
        acciones: &mut Vec<Accion>,
    ) {
        let vigente = mensaje.epoca() == self.log.epoca();
        if vigente
            && matches!(mensaje, MensajeNodo::Replicar { .. })
            && let Rol::Lider(liderazgo) = &mut self.rol
            && let Some(progreso) = liderazgo.progreso.get_mut(&de)
        {
            progreso.volvio_mensaje(respuesta.is_some());
        }
        if let Some(RespuestaNodo::EpocaVieja { epoca, coordinador }) = respuesta {
            if epoca > self.log.epoca() {
                traza!("el nodo {de} contesta EPOCA_VIEJA {epoca}");
                self.adoptar_epoca(ahora, epoca, acciones);
                if let Some(coordinador) = coordinador.filter(|id| *id != self.config.id) {
                    self.seguir(coordinador, ahora, acciones);
                }
            }
            return;
        }
        if !vigente {
            return;
        }
        match (mensaje, respuesta) {
            (MensajeNodo::Replicar { seq_anterior, .. }, Some(respuesta)) => {
                self.respuesta_a_replicar(ahora, de, *seq_anterior, respuesta, acciones)
            }
            (MensajeNodo::Election { .. }, Some(RespuestaNodo::Ok(_))) => {
                if matches!(self.rol, Rol::Candidato { .. }) {
                    traza!(
                        "el nodo {de} contesta OK: tiene más prioridad y sigue la elección él. Dejo de postularme y espero su COORDINATOR"
                    );
                    self.esperar_coordinador(ahora, acciones);
                }
            }
            (MensajeNodo::Election { .. }, respuesta) => {
                let acepta = matches!(respuesta, Some(RespuestaNodo::Acepto(_)));
                self.respuesta_a_election(ahora, de, acepta, acciones)
            }
            _ => {}
        }
    }

    /// En el líder: una réplica contestó un `REPLICAR`. Anota hasta dónde llegó, mira si con eso
    /// hay algo nuevo en una mayoría y, si la réplica sigue atrasada, le manda lo que sigue.
    fn respuesta_a_replicar(
        &mut self,
        ahora: Instante,
        de: u32,
        seq_anterior: u64,
        respuesta: RespuestaNodo,
        acciones: &mut Vec<Accion>,
    ) {
        let ultima_seq = self.log.ultima_seq();
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return;
        };
        let Some(progreso) = liderazgo.progreso.get_mut(&de) else {
            return;
        };
        progreso.registrar(seq_anterior, respuesta);
        let atrasada = progreso.proxima() <= ultima_seq;
        match respuesta {
            RespuestaNodo::Falta(seq) => {
                traza!("el nodo {de} contesta FALTA {seq}: le mando desde esa seq")
            }
            RespuestaNodo::NoCoincide => traza!(
                "el nodo {de} contesta NO_COINCIDE: retrocedo una entrada y le mando desde la seq {}",
                progreso.proxima()
            ),
            _ => {}
        }
        self.bombear(ahora, acciones);
        if atrasada {
            self.enviar_replicar(de, ahora, acciones);
        }
    }

    /// En el candidato: se resolvió el `ELECTION` que le había mandado a un nodo, que lo aceptó
    /// o no contestó. Cuando ya no falta la respuesta de nadie, cierra la elección.
    fn respuesta_a_election(
        &mut self,
        ahora: Instante,
        de: u32,
        acepta: bool,
        acciones: &mut Vec<Accion>,
    ) {
        let nodos = self.ids.len();
        let Rol::Candidato {
            aceptaron, faltan, ..
        } = &mut self.rol
        else {
            return;
        };
        faltan.remove(&de);
        if acepta {
            aceptaron.insert(de);
            traza!(
                "el nodo {de} contesta ACEPTO: me aceptan {} de {nodos}, contándome. Falta la respuesta de {}",
                aceptaron.len() + 1,
                faltan.len()
            );
        } else {
            traza!(
                "el nodo {de} no contesta mi ELECTION. Falta la respuesta de {}",
                faltan.len()
            );
        }
        if faltan.is_empty() {
            self.cerrar_eleccion(ahora, acciones);
        }
    }

    /// En el candidato: contestaron todos o venció la espera, y nadie con más prioridad contestó
    /// `OK`. Si lo aceptó una mayoría, contándose a sí mismo, asume; si no, espera y lo intenta
    /// más tarde con otra época.
    ///
    /// Como en el Bully, gana el que se postula y no recibe ningún `OK`. No asume apenas junta la
    /// mayoría porque al asumir anota una entrada, y esa entrada le sube la prioridad: dos nodos
    /// que se postulan a la vez podrían asumir los dos con el `ACEPTO` de un tercero y quedar
    /// sacándose el liderazgo uno al otro. Esperando las respuestas, el de menos prioridad
    /// recibe el `OK` del otro y se retira sin anotar nada.
    fn cerrar_eleccion(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        let nodos = self.ids.len();
        let Rol::Candidato { aceptaron, .. } = &self.rol else {
            return;
        };
        if (aceptaron.len() + 1) * 2 > nodos {
            self.asumir(ahora, acciones);
        } else {
            traza!(
                "me aceptaron {} de {nodos}, contándome: no es mayoría. Dejo de postularme y lo intento más tarde con otra época",
                aceptaron.len() + 1
            );
            self.esperar_coordinador(ahora, acciones);
        }
    }

    /// Pasa a réplica del nodo `lider`, coordinador de la época actual.
    fn seguir(&mut self, lider: u32, ahora: Instante, acciones: &mut Vec<Accion>) {
        self.dejar_liderazgo(acciones);
        if self.coordinador != Some(lider) {
            avisar(
                acciones,
                format!(
                    "el nodo {lider} asumió en la época {}: lo sigo",
                    self.log.epoca()
                ),
            );
        }
        self.coordinador = Some(lider);
        self.rol = Rol::Replica {
            ultimo_contacto: ahora.ms,
        };
    }

    /// Queda sin coordinador, esperando el `COORDINATOR` de quien gane la elección.
    fn esperar_coordinador(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        self.dejar_liderazgo(acciones);
        self.coordinador = None;
        self.rol = Rol::EsperandoCoordinador {
            vence: ahora.ms + self.espera_coordinador(),
        };
    }

    /// Se postula: toma una época nueva, la anota en disco y manda `ELECTION` a todos los demás.
    fn postularse(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        self.dejar_liderazgo(acciones);
        self.coordinador = None;
        let epoca = self.epoca_siguiente();
        if let Some(linea) = self.log.adoptar_epoca(epoca) {
            acciones.push(Accion::Anotar {
                lineas: vec![linea],
                esperar_disco: true,
            });
        }
        self.rol = Rol::Candidato {
            aceptaron: BTreeSet::new(),
            faltan: self.otros().into_iter().collect(),
            vence: ahora.ms + self.umbral(),
        };
        let prioridad = self.prioridad();
        avisar(
            acciones,
            format!("no hay coordinador: me postulo con la época {epoca} y mando ELECTION a todos"),
        );
        for a in self.otros() {
            acciones.push(Accion::Enviar {
                a,
                mensaje: MensajeNodo::Election {
                    id: self.config.id,
                    epoca,
                    epoca_ultima: prioridad.epoca_ultima,
                    seq_ultima: prioridad.seq_ultima,
                },
            });
        }
        if self.ids.len() == 1 {
            // un cluster de un solo nodo: no hay a quién esperar y él solo es la mayoría
            self.cerrar_eleccion(ahora, acciones);
        }
    }

    /// Asume como coordinador de la época actual: lo anuncia con `COORDINATOR`, anota una entrada
    /// vacía de su época y le manda a cada réplica un `REPLICAR` con ella, que además la pone al
    /// día si le falta algo. Las entradas que tenía sin confirmar las conserva: quedan confirmadas
    /// cuando se confirme la vacía, que viene después.
    fn asumir(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        let epoca = self.log.epoca();
        let otros = self.otros();
        let liderazgo = Liderazgo::nuevo(otros.iter().copied(), self.log.ultima_seq(), ahora.ms);
        avisar(
            acciones,
            format!(
                "me aceptó una mayoría: asumo en la época {epoca} con el log hasta la seq {} y mando COORDINATOR a todos",
                self.log.ultima_seq()
            ),
        );
        for a in &otros {
            acciones.push(Accion::Enviar {
                a: *a,
                mensaje: MensajeNodo::Coordinator {
                    id: self.config.id,
                    epoca,
                },
            });
        }
        traza!(
            "anoto la seq {}, una entrada vacía de mi época, y espero al disco. No atiendo hasta que la tenga una mayoría",
            liderazgo.seq_propia
        );
        let linea = self.log.agregar(epoca, Operacion::Vacia);
        acciones.push(Accion::Anotar {
            lineas: vec![linea],
            esperar_disco: true,
        });
        self.coordinador = Some(self.config.id);
        self.rol = Rol::Lider(liderazgo);
        for a in otros {
            self.enviar_replicar(a, ahora, acciones);
        }
        self.bombear(ahora, acciones);
    }

    /// Si era líder, les contesta a los que esperaban: a quien pidió la entrada que quedó sin
    /// confirmar, `SIN_QUORUM`, porque todavía no se sabe si va a quedar; a los que no llegó a
    /// decidir, `NO_LIDER`. El rol lo cambia quien llama.
    fn dejar_liderazgo(&mut self, acciones: &mut Vec<Accion>) {
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return;
        };
        if let Some(id) = liderazgo
            .pendiente
            .take()
            .and_then(|pendiente| pendiente.id)
        {
            acciones.push(Accion::Responder {
                id,
                respuesta: Respuesta::SinQuorum,
            });
        }
        for en_cola in liderazgo.cola.drain(..) {
            acciones.push(Accion::Responder {
                id: en_cola.id,
                respuesta: Respuesta::NoLider(None),
            });
        }
    }

    /// En el líder: confirma lo que ya está en una mayoría y decide las escrituras que esperan,
    /// de a una, hasta que haya una en curso o no quede ninguna.
    fn bombear(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        loop {
            self.avanzar_confirmado(ahora, acciones);
            if !self.decidir_una(ahora, acciones) {
                break;
            }
        }
    }

    /// En el líder: si hay entradas nuevas en una mayoría de los nodos, las confirma. Anota el
    /// commit, las aplica y le contesta a quien pidió la que estaba en curso. No manda ningún
    /// mensaje: el aviso de commit viaja en el próximo `REPLICAR`.
    ///
    /// Solo confirma contando réplicas una entrada de su propia época. Una entrada de una época
    /// anterior puede estar en una mayoría y que igual gane una elección un nodo que no la
    /// tiene, si su última entrada es de una época mayor; ese nodo la reemplazaría. Con una
    /// entrada de la época actual encima eso ya no puede pasar, y por eso las anteriores quedan
    /// confirmadas recién con ella.
    fn avanzar_confirmado(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) {
        let necesarias = self.config.confirmaciones_necesarias();
        let Rol::Lider(liderazgo) = &self.rol else {
            return;
        };
        let hasta = liderazgo.en_mayoria(necesarias, self.log.ultima_seq());
        let antes = self.log.confirmado();
        if hasta <= antes
            || self.log.epoca_de(hasta) != Some(self.log.epoca())
            || !self.confirmar(hasta, acciones)
        {
            return;
        }
        let confirmado = self.log.confirmado();
        if let Rol::Lider(liderazgo) = &self.rol {
            traza!(
                "la seq {confirmado} está en una mayoría (yo y {}): anoto COMMIT {confirmado} y aplico. El aviso a las réplicas va en el próximo REPLICAR",
                liderazgo.replicas_hasta(confirmado)
            );
        }
        self.contar_vencimientos(antes + 1, ahora);
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return;
        };
        let resuelta = liderazgo
            .pendiente
            .take_if(|pendiente| pendiente.seq <= confirmado);
        if let Some(EscrituraPendiente {
            seq, id: Some(id), ..
        }) = resuelta
        {
            let respuesta = self.respuesta_de(seq);
            acciones.push(Accion::Responder { id, respuesta });
        }
    }

    /// En el líder, que acaba de aplicar las entradas de `desde` a lo confirmado: pone al día la
    /// cuenta del vencimiento de las reservas. La lleva con su reloj, el que mide intervalos, y
    /// no con la hora del sistema.
    ///
    /// Si entre esas entradas está la vacía que anotó al asumir, recién ahora empieza a atender,
    /// y cuenta entera la duración de cada reserva que encontró sin comprar: la cuenta del líder
    /// anterior no la tiene nadie. Si no, empieza a contar cada reserva nueva y deja de contar
    /// las que dejaron de estar solo reservadas.
    fn contar_vencimientos(&mut self, desde: u64, ahora: Instante) {
        let confirmado = self.log.confirmado();
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return;
        };
        if (desde..=confirmado).contains(&liderazgo.seq_propia) {
            let reservadas = self.log.replicado().reservadas();
            if !reservadas.is_empty() {
                traza!(
                    "vuelvo a contar entera la duración de las reservas sin comprar, que son {}",
                    reservadas.len()
                );
            }
            for (reserva, duracion_ms) in reservadas {
                liderazgo.contar(reserva, ahora.ms + duracion_ms);
            }
            return;
        }
        for seq in desde..=confirmado {
            let Some(entrada) = self.log.entrada(seq) else {
                continue;
            };
            match &entrada.operacion {
                Operacion::Reservar {
                    reserva,
                    duracion_ms,
                    ..
                } => liderazgo.contar(*reserva, ahora.ms + duracion_ms),
                otra => {
                    if let Some(reserva) = otra.reserva() {
                        liderazgo.dejar_de_contar(reserva);
                    }
                }
            }
        }
    }

    /// Lo que se le contesta a quien pidió la entrada `seq`, ya aplicada.
    fn respuesta_de(&self, seq: u64) -> Respuesta {
        let Some(entrada) = self.log.entrada(seq) else {
            return Respuesta::Rechazado(format!("la seq {seq} no está en el log"));
        };
        if matches!(entrada.operacion, Operacion::Validar { .. }) {
            return Respuesta::Ok;
        }
        let Some(id) = entrada.operacion.reserva() else {
            return Respuesta::Ok;
        };
        match self.log.replicado().reserva(id) {
            Some(reserva) => Respuesta::reserva(id, reserva),
            None => Respuesta::Rechazado(format!("reserva {id} inexistente")),
        }
    }

    /// En el líder: toma la escritura que sigue en la cola, si puede. Solo decide con el log
    /// entero confirmado y aplicado, para decidir sobre un estado que no puede cambiar por una
    /// entrada anterior. Si el pedido se resuelve sin escribir, contesta; si no, anota la entrada,
    /// espera al disco y la manda a todas las réplicas. Devuelve `false` si no tomó ninguna.
    fn decidir_una(&mut self, ahora: Instante, acciones: &mut Vec<Accion>) -> bool {
        let al_dia = self.log.confirmado() == self.log.ultima_seq();
        let Rol::Lider(liderazgo) = &mut self.rol else {
            return false;
        };
        if liderazgo.pendiente.is_some() || !al_dia {
            return false;
        }
        let Some(en_cola) = liderazgo.cola.pop_front() else {
            return false;
        };
        let seq = self.log.ultima_seq() + 1;
        let vencida = match &en_cola.pedido {
            Pedido::Comprar { reserva, .. } | Pedido::Vencer { reserva } => {
                liderazgo.vencida(*reserva, ahora.ms)
            }
            _ => false,
        };
        let decision = en_cola.pedido.decidir(
            self.log.replicado(),
            seq,
            ahora.unix_ms,
            self.config.reserva_ms,
            vencida,
        );
        match decision {
            Decision::Responder(respuesta) => acciones.push(Accion::Responder {
                id: en_cola.id,
                respuesta,
            }),
            Decision::Escribir(operacion) => {
                traza!(
                    "decido la seq {seq}: {operacion}. La anoto en mi log y espero al disco. Todavía no la aplico"
                );
                let linea = self.log.agregar(self.log.epoca(), operacion);
                acciones.push(Accion::Anotar {
                    lineas: vec![linea],
                    esperar_disco: true,
                });
                liderazgo.pendiente = Some(EscrituraPendiente {
                    seq,
                    id: Some(en_cola.id),
                    desde: ahora.ms,
                });
                for replica in self.otros() {
                    self.enviar_replicar(replica, ahora, acciones);
                }
            }
        }
        true
    }

    /// Llegó un comando de un cliente. Solo atiende el líder, si ya confirmó su entrada vacía y
    /// sigue teniendo una mayoría: los demás contestan `NO_LIDER` con la dirección del
    /// coordinador, si lo conocen.
    fn atender_comando(
        &mut self,
        ahora: Instante,
        id: u64,
        comando: &Comando,
        acciones: &mut Vec<Accion>,
    ) {
        self.controlar_mayoria(ahora, acciones);
        if !self.atiende() {
            acciones.push(Accion::Responder {
                id,
                respuesta: self.no_lider(),
            });
            return;
        }
        match Pedido::desde_comando(comando) {
            Some(pedido) => self.encolar(ahora, id, pedido, acciones),
            None => acciones.push(Accion::Responder {
                id,
                respuesta: self.leer(comando),
            }),
        }
    }

    /// El propio nodo pide una escritura. Igual que la de un cliente, solo la toma el líder.
    fn atender_pedido(
        &mut self,
        ahora: Instante,
        id: u64,
        pedido: Pedido,
        acciones: &mut Vec<Accion>,
    ) {
        self.controlar_mayoria(ahora, acciones);
        if !self.atiende() {
            acciones.push(Accion::Responder {
                id,
                respuesta: self.no_lider(),
            });
            return;
        }
        self.encolar(ahora, id, pedido, acciones);
    }

    /// Pone una escritura en la cola del líder y, si no hay otra en curso, la decide. Si tiene
    /// que esperar lo deja en la traza: es lo que hace que dos pedidos sobre lo mismo no se
    /// decidan a la vez.
    fn encolar(&mut self, ahora: Instante, id: u64, pedido: Pedido, acciones: &mut Vec<Accion>) {
        let al_dia = self.log.confirmado() == self.log.ultima_seq();
        if let Rol::Lider(liderazgo) = &mut self.rol {
            match &liderazgo.pendiente {
                Some(pendiente) => traza!(
                    "hay una escritura en curso, la seq {}: el pedido espera en la cola",
                    pendiente.seq
                ),
                None if !al_dia => {
                    traza!("todavía no tengo todo mi log confirmado: el pedido espera en la cola")
                }
                None => {}
            }
            liderazgo.cola.push_back(PedidoEnCola {
                id,
                pedido,
                desde: ahora.ms,
            });
        }
        self.bombear(ahora, acciones);
    }

    /// `NO_LIDER` con la dirección para clientes del coordinador, si este nodo conoce a uno que
    /// no sea él mismo.
    fn no_lider(&self) -> Respuesta {
        let direccion = self
            .coordinador
            .filter(|id| *id != self.config.id)
            .and_then(|id| self.config.nodo(id))
            .map(|nodo| nodo.clientes.clone());
        Respuesta::NoLider(direccion)
    }

    /// Contesta una lectura con el estado de ventas, que tiene aplicado todo lo confirmado.
    fn leer(&self, comando: &Comando) -> Respuesta {
        let replicado = self.log.replicado();
        match comando {
            Comando::Ping => Respuesta::Ok,
            Comando::Eventos => {
                Respuesta::Eventos(replicado.eventos().map(ResumenEvento::de).collect())
            }
            Comando::Asientos { evento } => match replicado.evento(*evento) {
                Some(ev) => Respuesta::Asientos(ev.asientos_libres()),
                None => Respuesta::Rechazado(format!("evento {evento} inexistente")),
            },
            Comando::Estado { reserva } => match replicado.reserva(*reserva) {
                Some(r) => Respuesta::reserva(*reserva, r),
                None => Respuesta::Rechazado(format!("reserva {reserva} inexistente")),
            },
            Comando::Analytics { evento } => match replicado.evento(*evento) {
                Some(_) => Respuesta::Analytics {
                    ventas: replicado.ventas(*evento),
                    ingresados: replicado.ingresados(*evento),
                },
                None => Respuesta::Rechazado(format!("evento {evento} inexistente")),
            },
            Comando::Reservar { .. }
            | Comando::Comprar { .. }
            | Comando::Cancelar { .. }
            | Comando::Validar { .. } => Respuesta::ComandoInvalido,
        }
    }
}

/// Deja un aviso para quien opera el nodo: un cambio de rol o de coordinador. Con la traza
/// prendida lo anota ahí en el momento, así queda en orden con el resto de los pasos.
fn avisar(acciones: &mut Vec<Accion>, texto: String) {
    traza!("{texto}");
    acciones.push(Accion::Avisar(texto));
}
