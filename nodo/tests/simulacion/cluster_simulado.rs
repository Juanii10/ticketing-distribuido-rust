//! Un cluster de nodos simulados, con el reloj, la red y el disco en manos del test.

use crate::en_vuelo::EnVuelo;
use crate::nodo_simulado::NodoSimulado;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::accion::Accion;
use nodo::comando::Comando;
use nodo::config::Config;
use nodo::entrada_log::EntradaLog;
use nodo::estado_nodo::EstadoNodo;
use nodo::estado_replicado::EstadoReplicado;
use nodo::estrategia_sincronizacion::EstrategiaSincronizacion;
use nodo::evento_nodo::EventoNodo;
use nodo::instante::Instante;
use nodo::linea_log::LineaLog;
use nodo::log_nodo::LogNodo;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;
use nodo::pedido::Pedido;
use nodo::respuesta::Respuesta;
use nodo::respuesta_nodo::RespuestaNodo;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// Período del latido en el cluster simulado, en milisegundos.
pub const LATIDO: u64 = 100;
/// Latidos que se pueden perder antes de dar a un nodo por caído.
const PERDIDOS: u32 = 3;
/// Tiempo sin noticias a partir del cual se da algo por caído.
pub const UMBRAL: u64 = LATIDO * PERDIDOS as u64;
/// Cada cuánto le llega un tic a cada nodo.
const PASO: u64 = 25;
/// Id del único evento del catálogo.
pub const EVENTO: u32 = 7;
/// Cuánto dura una reserva si el test no pide otra cosa, en milisegundos.
pub const RESERVA: u64 = 300_000;
/// Hora del sistema, en milisegundos UNIX, cuando el reloj simulado está en cero.
pub const INICIO_UNIX: u64 = 1_800_000_000_000;

/// Estado de ventas inicial: un evento de diez filas de cincuenta asientos.
fn catalogo() -> EstadoReplicado {
    EstadoReplicado::nuevo(vec![Evento::nuevo(
        EVENTO,
        "Prueba",
        vec![Zona::nueva(10, 50)],
    )])
}

/// Las entradas de un log como `(seq, época)`.
fn resumen(log: &LogNodo) -> Vec<(u64, u64)> {
    log.desde(1, usize::MAX)
        .iter()
        .map(|entrada| (entrada.seq, entrada.epoca))
        .collect()
}

/// El log que el nodo tendría si se cortara la luz ahora: lo que sale de leer las líneas que ya
/// están en su disco.
fn duradero(id: u32, nodo: &NodoSimulado) -> LogNodo {
    LogNodo::recuperar(catalogo(), &nodo.archivo[..nodo.en_disco])
        .unwrap_or_else(|error| panic!("el disco del nodo {id} no se puede leer: {error}"))
}

/// Controla que lo que un nodo dice en un mensaje esté en su disco antes de mandarlo: la época
/// con la que habla y las entradas que nombra.
fn verificar_mensaje(id: u32, nodo: &NodoSimulado, mensaje: &MensajeNodo) {
    let disco = duradero(id, nodo);
    assert!(
        disco.epoca() >= mensaje.epoca(),
        "el nodo {id} manda un mensaje con la época {}, que no tiene en disco",
        mensaje.epoca()
    );
    match mensaje {
        MensajeNodo::Replicar {
            seq_anterior,
            epoca_anterior,
            entradas,
            ..
        } => {
            assert_eq!(
                disco.epoca_de(*seq_anterior),
                Some(*epoca_anterior),
                "el nodo {id} manda como anterior una entrada que no tiene en disco"
            );
            for (posicion, (epoca, _)) in entradas.iter().enumerate() {
                assert_eq!(
                    disco.epoca_de(seq_anterior + 1 + posicion as u64),
                    Some(*epoca),
                    "el nodo {id} manda una entrada que no tiene en disco"
                );
            }
        }
        MensajeNodo::Election {
            epoca_ultima,
            seq_ultima,
            ..
        } => assert_eq!(
            (disco.ultima_seq(), disco.epoca_de(disco.ultima_seq())),
            (*seq_ultima, Some(*epoca_ultima)),
            "el nodo {id} se postula con un log que no es el que tiene en disco"
        ),
        MensajeNodo::Coordinator { .. } => {}
    }
}

/// Controla que lo que un nodo contesta esté en su disco antes de contestarlo: es la regla de
/// esperar al disco. `a_replicar` dice si contesta un `REPLICAR`, donde el número de un `OK` es
/// una secuencia; en los demás es una época.
fn verificar_respuesta(id: u32, nodo: &NodoSimulado, a_replicar: bool, respuesta: RespuestaNodo) {
    let disco = duradero(id, nodo);
    match respuesta {
        RespuestaNodo::Ok(seq) if a_replicar => assert!(
            disco.ultima_seq() >= seq,
            "el nodo {id} contesta OK {seq} y no tiene esa entrada en disco"
        ),
        RespuestaNodo::Ok(epoca)
        | RespuestaNodo::Acepto(epoca)
        | RespuestaNodo::EpocaVieja { epoca, .. } => assert!(
            disco.epoca() >= epoca,
            "el nodo {id} contesta con la época {epoca}, que no tiene en disco"
        ),
        RespuestaNodo::Falta(_) | RespuestaNodo::NoCoincide => {}
    }
}

/// Cluster simulado. Todo pasa en un solo hilo y en el orden que decide el test.
pub struct ClusterSimulado {
    /// Los nodos, por id.
    nodos: BTreeMap<u32, NodoSimulado>,
    /// La configuración de cada nodo, para volver a levantarlo.
    configs: BTreeMap<u32, Arc<Config>>,
    /// Reloj simulado, en milisegundos.
    ahora: u64,
    /// Cuánto tiene adelantada la hora del sistema cada nodo, en milisegundos. Los que no están
    /// tienen la hora bien.
    adelantos: BTreeMap<u32, u64>,
    /// Mensajes y respuestas que salieron y todavía no llegaron, en el orden en que salieron.
    en_vuelo: VecDeque<EnVuelo>,
    /// Pares de nodos que no se pueden hablar, con el id menor primero.
    cortes: BTreeSet<(u32, u32)>,
    /// Nodos cuyos `REPLICAR` se pierden todos, para armar el caso de un líder que anota una
    /// entrada y no llega a mandársela a nadie.
    sin_replicar: BTreeSet<u32>,
    /// Lo que se le contestó a cada comando de un cliente, por número de comando.
    respuestas: BTreeMap<u64, Respuesta>,
    /// Cuántos comandos de clientes entraron.
    comandos: u64,
    /// Los avisos de todos los nodos, en orden.
    avisos: Vec<String>,
    /// Quién fue líder en cada época.
    lideres: BTreeMap<u64, u32>,
    /// Las entradas que algún nodo dio por confirmadas, en orden, cada una con la época y el
    /// momento en que se confirmó por primera vez.
    confirmadas: Vec<(EntradaLog, u64, u64)>,
    /// El momento en que se anotó por primera vez cada entrada, que es cuando su líder la
    /// decidió. La clave es la secuencia y la época de la entrada.
    anotadas: BTreeMap<(u64, u64), u64>,
}

impl ClusterSimulado {
    /// Cluster de `cantidad` nodos, con ids de 1 a `cantidad`, que arrancan todos a la vez.
    pub fn nuevo(cantidad: u32) -> Self {
        ClusterSimulado::con_lote(cantidad, 100)
    }

    /// Cluster de `cantidad` nodos donde el líder manda hasta `lote` entradas por mensaje.
    pub fn con_lote(cantidad: u32, lote: usize) -> Self {
        ClusterSimulado::con(cantidad, lote, RESERVA)
    }

    /// Cluster de `cantidad` nodos donde el líder manda hasta `lote` entradas por mensaje y las
    /// reservas duran `reserva_ms`.
    pub fn con(cantidad: u32, lote: usize, reserva_ms: u64) -> Self {
        let texto: String = (1..=cantidad)
            .map(|id| format!("{id} 127.0.0.1:{} 127.0.0.1:{}\n", 7000 + id, 8000 + id))
            .collect();
        let mut cluster = ClusterSimulado {
            nodos: BTreeMap::new(),
            configs: BTreeMap::new(),
            ahora: 0,
            adelantos: BTreeMap::new(),
            en_vuelo: VecDeque::new(),
            cortes: BTreeSet::new(),
            sin_replicar: BTreeSet::new(),
            respuestas: BTreeMap::new(),
            comandos: 0,
            avisos: Vec::new(),
            lideres: BTreeMap::new(),
            confirmadas: Vec::new(),
            anotadas: BTreeMap::new(),
        };
        for id in 1..=cantidad {
            let mut config = Config::desde_texto(id, &texto, LATIDO, PERDIDOS)
                .expect("la configuración del cluster simulado es válida");
            config.sincronizacion = EstrategiaSincronizacion::Lote(lote);
            config.reserva_ms = reserva_ms;
            let config = Arc::new(config);
            let estado = EstadoNodo::nuevo(
                Arc::clone(&config),
                LogNodo::nuevo(catalogo()),
                cluster.instante(),
            );
            cluster.configs.insert(id, config);
            cluster.nodos.insert(
                id,
                NodoSimulado {
                    estado: Some(estado),
                    archivo: Vec::new(),
                    en_disco: 0,
                    pausado: false,
                    buzon: Vec::new(),
                },
            );
        }
        cluster
    }

    /// El momento actual, como se lo pasa el cluster a un nodo que tiene la hora bien.
    pub fn instante(&self) -> Instante {
        Instante {
            ms: self.ahora,
            unix_ms: INICIO_UNIX + self.ahora,
        }
    }

    /// El momento actual, como se lo pasa el cluster a ese nodo: el reloj que mide intervalos
    /// es el mismo para todos, y la hora del sistema es la de cada uno.
    fn instante_de(&self, id: u32) -> Instante {
        let adelanto = self.adelantos.get(&id).copied().unwrap_or(0);
        Instante {
            ms: self.ahora,
            unix_ms: INICIO_UNIX + self.ahora + adelanto,
        }
    }

    /// Adelanta `ms` milisegundos la hora del sistema de un nodo, sin que pase el tiempo.
    pub fn adelantar_hora(&mut self, id: u32, ms: u64) {
        *self.adelantos.entry(id).or_insert(0) += ms;
    }

    /// Deja pasar `ms` milisegundos. Cada tanto le llega un tic a cada nodo, y todo lo que se
    /// mandan llega enseguida y en el orden en que salió.
    pub fn avanzar(&mut self, ms: u64) {
        let hasta = self.ahora + ms;
        while self.ahora < hasta {
            self.tic_todos(PASO.min(hasta - self.ahora));
            self.entregar_todo();
        }
    }

    /// Adelanta el reloj `ms` milisegundos y le pasa un tic a cada nodo, sin entregar nada de lo
    /// que está en vuelo.
    pub fn tic_todos(&mut self, ms: u64) {
        self.ahora += ms;
        for id in self.ids() {
            if self.atiende_eventos(id) {
                self.procesar(id, EventoNodo::Tic);
            }
        }
    }

    /// Los ids de todos los nodos, en orden.
    pub fn ids(&self) -> Vec<u32> {
        self.nodos.keys().copied().collect()
    }

    /// Los nodos que están caídos.
    pub fn caidos(&self) -> Vec<u32> {
        self.nodos
            .iter()
            .filter(|(_, nodo)| nodo.estado.is_none())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Los nodos que están vivos y detenidos.
    pub fn detenidos(&self) -> Vec<u32> {
        self.nodos
            .iter()
            .filter(|(_, nodo)| nodo.pausado)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Los nodos que están vivos y sin detener.
    pub fn atendiendo(&self) -> Vec<u32> {
        self.ids()
            .into_iter()
            .filter(|id| self.atiende_eventos(*id))
            .collect()
    }

    /// Si el nodo está vivo y no está detenido.
    fn atiende_eventos(&self, id: u32) -> bool {
        self.nodos
            .get(&id)
            .is_some_and(|nodo| nodo.estado.is_some() && !nodo.pausado)
    }

    /// Si dos nodos no se pueden hablar.
    fn cortado(&self, a: u32, b: u32) -> bool {
        self.cortes.contains(&(a.min(b), a.max(b)))
    }

    /// Posiciones de lo que está en vuelo y puede llegar ahora. Lo que espera un vencimiento
    /// todavía no puede.
    pub fn listos(&self) -> Vec<usize> {
        self.en_vuelo
            .iter()
            .enumerate()
            .filter(|(_, item)| match item {
                EnVuelo::Ida { .. } => true,
                EnVuelo::Vuelta { desde, .. } => *desde <= self.ahora,
            })
            .map(|(posicion, _)| posicion)
            .collect()
    }

    /// Lo próximo que va a llegar si se entrega en orden.
    pub fn proximo(&self) -> Option<&EnVuelo> {
        self.listos()
            .first()
            .and_then(|posicion| self.en_vuelo.get(*posicion))
    }

    /// Entrega lo que está en vuelo en esa posición.
    pub fn entregar_uno(&mut self, posicion: usize) {
        if let Some(item) = self.en_vuelo.remove(posicion) {
            self.entregar(item);
        }
    }

    /// Entrega lo próximo que puede llegar. Devuelve `false` si no había nada.
    pub fn entregar_siguiente(&mut self) -> bool {
        match self.listos().first() {
            Some(posicion) => {
                self.entregar_uno(*posicion);
                true
            }
            None => false,
        }
    }

    /// Pierde lo que está en vuelo en esa posición: el mensaje no llega, o no llega su
    /// respuesta. Quien lo mandó se entera cuando vence la espera.
    pub fn perder_uno(&mut self, posicion: usize) {
        let Some(item) = self.en_vuelo.remove(posicion) else {
            return;
        };
        let desde = self.ahora + UMBRAL;
        self.en_vuelo.push_back(match item {
            EnVuelo::Ida { de, a, mensaje } => EnVuelo::Vuelta {
                de: a,
                a: de,
                mensaje,
                respuesta: None,
                desde,
            },
            EnVuelo::Vuelta {
                de,
                a,
                mensaje,
                respuesta: Some(_),
                ..
            } => EnVuelo::Vuelta {
                de,
                a,
                mensaje,
                respuesta: None,
                desde,
            },
            sin_respuesta => sin_respuesta,
        });
    }

    /// Pierde lo próximo que iba a llegar.
    pub fn perder_siguiente(&mut self) {
        if let Some(posicion) = self.listos().first() {
            self.perder_uno(*posicion);
        }
    }

    /// Entrega todo lo que está en vuelo y lo que eso genere, hasta que no quede nada que pueda
    /// llegar ahora. Lo que espera un vencimiento queda en vuelo.
    pub fn entregar_todo(&mut self) {
        let mut entregas = 0;
        while self.entregar_siguiente() {
            entregas += 1;
            assert!(
                entregas < 100_000,
                "los nodos no paran de mandarse mensajes"
            );
        }
    }

    /// Hace llegar un mensaje o una respuesta a su destino, si puede llegar.
    fn entregar(&mut self, item: EnVuelo) {
        match item {
            EnVuelo::Ida { de, a, mensaje } => {
                let sin_respuesta = |desde| EnVuelo::Vuelta {
                    de: a,
                    a: de,
                    mensaje: mensaje.clone(),
                    respuesta: None,
                    desde,
                };
                let filtrado = self.sin_replicar.contains(&de)
                    && matches!(mensaje, MensajeNodo::Replicar { .. });
                if filtrado || self.cortado(de, a) {
                    // no llega, y quien lo mandó se entera recién cuando vence la espera
                    self.en_vuelo.push_back(sin_respuesta(self.ahora + UMBRAL));
                    return;
                }
                let destino = self.nodos.get_mut(&a).expect("nodo desconocido");
                if destino.estado.is_none() {
                    // caído: la conexión se rechaza enseguida
                    self.en_vuelo.push_back(sin_respuesta(self.ahora));
                    return;
                }
                if destino.pausado {
                    // detenido: el mensaje le queda para cuando se reanude, y quien lo mandó
                    // deja de esperar cuando vence la espera
                    destino.buzon.push(EnVuelo::Ida {
                        de,
                        a,
                        mensaje: mensaje.clone(),
                    });
                    self.en_vuelo.push_back(sin_respuesta(self.ahora + UMBRAL));
                    return;
                }
                let respuesta = self.procesar(a, EventoNodo::Mensaje(mensaje.clone()));
                self.en_vuelo.push_back(EnVuelo::Vuelta {
                    de: a,
                    a: de,
                    mensaje,
                    respuesta,
                    desde: self.ahora,
                });
            }
            EnVuelo::Vuelta {
                de,
                a,
                mensaje,
                respuesta,
                desde,
            } => {
                if respuesta.is_some() && self.cortado(de, a) {
                    // la respuesta se pierde en el camino
                    self.en_vuelo.push_back(EnVuelo::Vuelta {
                        de,
                        a,
                        mensaje,
                        respuesta: None,
                        desde: self.ahora + UMBRAL,
                    });
                    return;
                }
                let destino = self.nodos.get_mut(&a).expect("nodo desconocido");
                if destino.estado.is_none() {
                    return;
                }
                if destino.pausado {
                    destino.buzon.push(EnVuelo::Vuelta {
                        de,
                        a,
                        mensaje,
                        respuesta,
                        desde,
                    });
                    return;
                }
                let contesta = self.procesar(
                    a,
                    EventoNodo::Respuesta {
                        de,
                        mensaje,
                        respuesta,
                    },
                );
                assert!(
                    contesta.is_none(),
                    "el nodo {a} contesta a algo que no es un mensaje"
                );
            }
        }
    }

    /// Le pasa un evento a un nodo y ejecuta las acciones que devuelve, en orden. Devuelve lo que
    /// el nodo le contesta a quien le mandó el mensaje, si el evento era un mensaje.
    fn procesar(&mut self, id: u32, evento: EventoNodo) -> Option<RespuestaNodo> {
        let instante = self.instante_de(id);
        let nodo = self.nodos.get_mut(&id).expect("nodo desconocido");
        let a_replicar = matches!(evento, EventoNodo::Mensaje(MensajeNodo::Replicar { .. }));
        let acciones = nodo.estado.as_mut()?.manejar(instante, evento);
        let mut contesta = None;
        for accion in acciones {
            match accion {
                Accion::Anotar {
                    lineas,
                    esperar_disco,
                } => {
                    assert!(
                        esperar_disco
                            || lineas
                                .iter()
                                .all(|linea| matches!(linea, LineaLog::Commit(_))),
                        "el nodo {id} anota sin esperar al disco algo que no es un commit"
                    );
                    for linea in &lineas {
                        if let LineaLog::Entrada(entrada) = linea {
                            self.anotadas
                                .entry((entrada.seq, entrada.epoca))
                                .or_insert(self.ahora);
                        }
                    }
                    nodo.archivo.extend(lineas);
                    if esperar_disco {
                        nodo.en_disco = nodo.archivo.len();
                    }
                }
                Accion::Enviar { a, mensaje } => {
                    verificar_mensaje(id, nodo, &mensaje);
                    self.en_vuelo.push_back(EnVuelo::Ida { de: id, a, mensaje });
                }
                Accion::ContestarNodo(respuesta) => {
                    verificar_respuesta(id, nodo, a_replicar, respuesta);
                    assert!(
                        contesta.is_none(),
                        "el nodo {id} contesta dos veces el mismo mensaje"
                    );
                    contesta = Some(respuesta);
                }
                Accion::Responder {
                    id: comando,
                    respuesta,
                } => {
                    let anterior = self.respuestas.insert(comando, respuesta);
                    assert!(
                        anterior.is_none(),
                        "el nodo {id} contesta dos veces el comando {comando}"
                    );
                }
                Accion::Avisar(texto) => self.avisos.push(format!("nodo {id}: {texto}")),
                Accion::Detener(motivo) => panic!("el nodo {id} se detuvo: {motivo}"),
            }
        }
        self.verificar(id);
        contesta
    }

    /// Controla, después de un evento en el nodo `id`, lo que el protocolo tiene que cumplir
    /// siempre: un solo líder por época, lo confirmado es igual en todos los nodos y no cambia
    /// nunca, quien asume tiene en su log todo lo que se confirmó antes, y ninguna reserva se
    /// libera por vencimiento antes de tiempo.
    fn verificar(&mut self, id: u32) {
        let Some(estado) = self.nodos.get(&id).and_then(|nodo| nodo.estado.as_ref()) else {
            return;
        };
        let log = estado.log();
        if estado.es_lider() {
            let nodos = self.nodos.len() as u64;
            let posicion = self.nodos.keys().position(|otro| *otro == id);
            assert_eq!(
                Some((log.epoca() % nodos) as usize),
                posicion,
                "el nodo {id} es líder en la época {}, que no es de las suyas",
                log.epoca()
            );
            let anterior = self.lideres.insert(log.epoca(), id);
            assert!(
                anterior.is_none_or(|otro| otro == id),
                "dos líderes en la época {}: los nodos {anterior:?} y {id}",
                log.epoca()
            );
        }
        for seq in 1..=log.confirmado() {
            let entrada = log
                .entrada(seq)
                .unwrap_or_else(|| panic!("el nodo {id} confirmó la seq {seq} y no la tiene"));
            match self.confirmadas.get(seq as usize - 1) {
                Some((conocida, _, _)) => assert_eq!(
                    conocida, entrada,
                    "el nodo {id} tiene confirmada en la seq {seq} una entrada distinta de la que confirmó otro"
                ),
                None => {
                    self.verificar_vencimiento(entrada);
                    self.confirmadas
                        .push((entrada.clone(), log.epoca(), self.ahora));
                }
            }
        }
        if estado.es_lider() {
            for (entrada, epoca, _) in &self.confirmadas {
                assert!(
                    *epoca >= log.epoca() || log.entrada(entrada.seq) == Some(entrada),
                    "el nodo {id} es líder en la época {} sin la seq {}, que se confirmó en la época {epoca}",
                    log.epoca(),
                    entrada.seq
                );
            }
        }
    }

    /// Controla una entrada que se acaba de confirmar por primera vez. Si libera una reserva
    /// por vencimiento, su líder la tuvo que decidir cuando ya había pasado la duración de la
    /// reserva desde que quedó confirmada: antes de eso ningún líder pudo terminar de contarla,
    /// ni el que la creó ni uno que asumió después.
    fn verificar_vencimiento(&self, entrada: &EntradaLog) {
        let Operacion::Liberar {
            reserva,
            motivo: MotivoLiberacion::Vencio,
        } = &entrada.operacion
        else {
            return;
        };
        // el id de una reserva es la secuencia de la entrada que la creó
        let Some((
            EntradaLog {
                operacion: Operacion::Reservar { duracion_ms, .. },
                ..
            },
            _,
            confirmada,
        )) = self.confirmadas.get(*reserva as usize - 1)
        else {
            panic!("se venció la reserva {reserva}, que no está confirmada");
        };
        let decidida = self.anotadas[&(entrada.seq, entrada.epoca)];
        assert!(
            decidida >= confirmada + duracion_ms,
            "la reserva {reserva} dura {duracion_ms} ms y se venció a los {} ms de confirmada",
            decidida.saturating_sub(*confirmada)
        );
    }

    /// Mata el proceso de un nodo. Lo que había escrito en su archivo queda.
    pub fn matar(&mut self, id: u32) {
        let nodo = self.nodos.get_mut(&id).expect("nodo desconocido");
        nodo.estado = None;
        nodo.pausado = false;
        nodo.buzon.clear();
    }

    /// Corta la luz de la máquina de un nodo: además de caerse, pierde lo que había escrito sin
    /// esperar al disco.
    pub fn apagar(&mut self, id: u32) {
        self.matar(id);
        let nodo = self.nodos.get_mut(&id).expect("nodo desconocido");
        nodo.archivo.truncate(nodo.en_disco);
    }

    /// Vuelve a levantar un nodo caído, que arranca leyendo su archivo de log.
    pub fn revivir(&mut self, id: u32) {
        let instante = self.instante_de(id);
        let config = Arc::clone(&self.configs[&id]);
        let nodo = self.nodos.get_mut(&id).expect("nodo desconocido");
        assert!(nodo.estado.is_none(), "el nodo {id} no está caído");
        let log = LogNodo::recuperar(catalogo(), &nodo.archivo)
            .unwrap_or_else(|error| panic!("el nodo {id} no puede leer su log: {error}"));
        nodo.en_disco = nodo.archivo.len();
        nodo.estado = Some(EstadoNodo::nuevo(config, log, instante));
        self.verificar(id);
    }

    /// Detiene el proceso de un nodo sin matarlo, como con `SIGSTOP`.
    pub fn pausar(&mut self, id: u32) {
        self.nodos.get_mut(&id).expect("nodo desconocido").pausado = true;
    }

    /// Reanuda un nodo detenido. Lo primero que hace es leer lo que le llegó mientras tanto;
    /// quienes le mandaron esos mensajes ya dejaron de esperar la respuesta. Lo que manda al
    /// reanudarse queda en vuelo.
    pub fn reanudar(&mut self, id: u32) {
        let nodo = self.nodos.get_mut(&id).expect("nodo desconocido");
        nodo.pausado = false;
        for item in std::mem::take(&mut nodo.buzon) {
            match item {
                EnVuelo::Ida { mensaje, .. } => {
                    self.procesar(id, EventoNodo::Mensaje(mensaje));
                }
                EnVuelo::Vuelta {
                    de,
                    mensaje,
                    respuesta,
                    ..
                } => {
                    self.procesar(
                        id,
                        EventoNodo::Respuesta {
                            de,
                            mensaje,
                            respuesta,
                        },
                    );
                }
            }
        }
    }

    /// Corta la comunicación entre dos nodos, en los dos sentidos.
    pub fn cortar(&mut self, a: u32, b: u32) {
        self.cortes.insert((a.min(b), a.max(b)));
    }

    /// Deja a un nodo sin comunicación con todos los demás.
    pub fn aislar(&mut self, id: u32) {
        let otros: Vec<u32> = self.nodos.keys().copied().filter(|o| *o != id).collect();
        for otro in otros {
            self.cortar(id, otro);
        }
    }

    /// Repara todos los cortes.
    pub fn unir(&mut self) {
        self.cortes.clear();
    }

    /// Desde ahora se pierden todos los `REPLICAR` que mande ese nodo.
    pub fn perder_replicar_de(&mut self, id: u32) {
        self.sin_replicar.insert(id);
    }

    /// Deja de perder los `REPLICAR` de todos los nodos.
    pub fn dejar_pasar_replicar(&mut self) {
        self.sin_replicar.clear();
    }

    /// Un cliente le manda un comando a un nodo, y lo que el nodo mande por eso queda en vuelo.
    /// Devuelve el número con el que después se busca la respuesta.
    pub fn pedir(&mut self, id: u32, comando: Comando) -> u64 {
        assert!(self.atiende_eventos(id), "el nodo {id} no está atendiendo");
        self.comandos += 1;
        let numero = self.comandos;
        self.procesar(
            id,
            EventoNodo::Comando {
                id: numero,
                comando,
            },
        );
        numero
    }

    /// Un cliente le manda un comando a un nodo y todo lo que eso genera llega enseguida.
    /// Devuelve el número con el que después se busca la respuesta.
    pub fn comando(&mut self, id: u32, comando: Comando) -> u64 {
        let numero = self.pedir(id, comando);
        self.entregar_todo();
        numero
    }

    /// El propio nodo se pide una escritura, como hace quien lleva adelante una compra cuando
    /// pagos o mail le contestan. Todo lo que eso genera llega enseguida. Devuelve el número con
    /// el que después se busca la respuesta.
    pub fn pedido(&mut self, id: u32, pedido: Pedido) -> u64 {
        assert!(self.atiende_eventos(id), "el nodo {id} no está atendiendo");
        self.comandos += 1;
        let numero = self.comandos;
        self.procesar(id, EventoNodo::Pedido { id: numero, pedido });
        self.entregar_todo();
        numero
    }

    /// Lo que hace cada tanto la tarea que retoma lo pendiente: le pregunta al nodo qué reservas
    /// vencieron y le pide que libere cada una. Lo que el nodo mande por eso queda en vuelo.
    /// Devuelve las reservas que el nodo dio por vencidas.
    pub fn revisar(&mut self, id: u32) -> Vec<u64> {
        assert!(self.atiende_eventos(id), "el nodo {id} no está atendiendo");
        let (vencidas, _) = self.nodo(id).por_retomar(self.instante_de(id));
        for reserva in &vencidas {
            self.comandos += 1;
            let numero = self.comandos;
            self.procesar(
                id,
                EventoNodo::Pedido {
                    id: numero,
                    pedido: Pedido::Vencer { reserva: *reserva },
                },
            );
        }
        vencidas
    }

    /// Un cliente le pide a un nodo `cantidad` asientos del evento. Es un pedido nuevo, con un
    /// id que no usó ningún otro.
    pub fn reservar(&mut self, id: u32, cantidad: usize) -> u64 {
        let id_pedido = format!("p-{}", self.comandos + 1);
        self.reservar_con(id, &id_pedido, cantidad)
    }

    /// Un cliente le pide a un nodo `cantidad` asientos del evento con ese id de pedido, que es
    /// el que repite cuando reintenta.
    pub fn reservar_con(&mut self, id: u32, id_pedido: &str, cantidad: usize) -> u64 {
        self.comando(
            id,
            Comando::Reservar {
                id_pedido: id_pedido.to_string(),
                evento: EVENTO,
                cantidad,
            },
        )
    }

    /// Lo que se le contestó al comando con ese número, si ya se le contestó.
    pub fn respuesta(&self, numero: u64) -> Option<&Respuesta> {
        self.respuestas.get(&numero)
    }

    /// El estado de un nodo vivo.
    pub fn nodo(&self, id: u32) -> &EstadoNodo {
        self.nodos
            .get(&id)
            .and_then(|nodo| nodo.estado.as_ref())
            .unwrap_or_else(|| panic!("el nodo {id} está caído"))
    }

    /// Los nodos vivos que son líder, en orden de id. Puede haber más de uno si alguno quedó
    /// con una época vieja y todavía no se enteró.
    pub fn lideres(&self) -> Vec<u32> {
        self.nodos
            .iter()
            .filter(|(_, nodo)| nodo.estado.as_ref().is_some_and(EstadoNodo::es_lider))
            .map(|(id, _)| *id)
            .collect()
    }

    /// El líder, si entre los nodos vivos hay exactamente uno.
    pub fn lider(&self) -> Option<u32> {
        match self.lideres().as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    /// Las entradas del log de un nodo como `(seq, época)`.
    pub fn log(&self, id: u32) -> Vec<(u64, u64)> {
        resumen(self.nodo(id).log())
    }

    /// Las líneas que un nodo escribió en su archivo de log.
    pub fn archivo(&self, id: u32) -> &[LineaLog] {
        &self.nodos[&id].archivo
    }

    /// Si algún nodo dejó un aviso que contiene ese texto.
    pub fn hubo_aviso(&self, texto: &str) -> bool {
        self.avisos.iter().any(|aviso| aviso.contains(texto))
    }
}
