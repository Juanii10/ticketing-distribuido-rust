//! Simulador con tiempo virtual: hace de red, de reloj y de detector de caídas para los nodos de
//! un algoritmo, y mide la elección.

use crate::accion::Accion;
use crate::alarma::Alarma;
use crate::algoritmo::Algoritmo;
use crate::azar::Azar;
use crate::escenario::{Escenario, VENTANA_DETECCION};
use crate::evento::Evento;
use crate::prioridad::Prioridad;
use crate::programado::Programado;
use crate::que::Que;
use crate::resultado::Resultado;
use crate::tiempos::Tiempos;
use std::collections::{BinaryHeap, HashMap};

/// Tiempo virtual máximo de una corrida, en microsegundos.
const LIMITE: u64 = 120_000_000;

/// Corre una elección de un algoritmo sobre un escenario. No usa hilos ni sockets: los mensajes
/// son entradas de una agenda ordenada por tiempo, así cada corrida se repite igual con la misma
/// semilla.
pub struct Simulador<A: Algoritmo> {
    /// Nodos del cluster; el de id `i` está en la posición `i - 1`.
    nodos: Vec<A>,
    /// Cuáles están vivos.
    vivos: Vec<bool>,
    /// Prioridad de cada nodo, para verificar al que asume.
    prioridades: Vec<Prioridad>,
    /// Lo que falta que pase, ordenado por tiempo.
    agenda: BinaryHeap<Programado<A::Mensaje>>,
    /// Contador para desempatar sucesos del mismo instante.
    orden: u64,
    /// Instante actual.
    ahora: u64,
    /// Última programación de cada alarma de cada nodo.
    generaciones: HashMap<(u32, Alarma), u64>,
    /// Azar de la red y de la detección.
    azar: Azar,
    /// Tiempos de la red.
    tiempos: Tiempos,
    /// Última entrada confirmada del escenario.
    confirmado: (u64, u64),
    /// Nodos que asumieron, como (época, nodo, instante).
    asunciones: Vec<(u64, u32, u64)>,
    /// A quién reconoce cada nodo como coordinador, como (coordinador, época, instante).
    lider_visto: Vec<Option<(u32, u64, u64)>>,
    /// Lo medido hasta ahora.
    resultado: Resultado,
    /// Si se imprime cada mensaje y cada cambio de coordinador.
    traza: bool,
}

impl<A: Algoritmo> Simulador<A> {
    /// Arma el cluster del escenario y agenda las detecciones y las caídas.
    pub fn nuevo(escenario: &Escenario, semilla: u64) -> Self {
        let ids: Vec<u32> = (1..=escenario.n as u32).collect();
        let tiempos = Tiempos::nuevo(escenario.falla_visible);
        let prioridades: Vec<Prioridad> = ids
            .iter()
            .zip(&escenario.logs)
            .map(|(id, (epoca_ultima, seq_ultima))| Prioridad {
                epoca_ultima: *epoca_ultima,
                seq_ultima: *seq_ultima,
                id: *id,
            })
            .collect();
        let nodos = ids
            .iter()
            .zip(&prioridades)
            .map(|(id, prioridad)| {
                A::nuevo(
                    *id,
                    &ids,
                    *prioridad,
                    escenario.epoca,
                    escenario.lider_caido,
                    tiempos,
                )
            })
            .collect();
        let mut simulador = Simulador {
            nodos,
            vivos: vec![true; escenario.n],
            prioridades,
            agenda: BinaryHeap::new(),
            orden: 0,
            ahora: 0,
            generaciones: HashMap::new(),
            azar: Azar::nuevo(semilla ^ 0xA5A5_5A5A),
            tiempos,
            confirmado: escenario.confirmado,
            asunciones: Vec::new(),
            lider_visto: vec![Some((escenario.lider_caido, escenario.epoca, 0)); escenario.n],
            resultado: Resultado::default(),
            traza: false,
        };
        simulador.vivos[escenario.lider_caido as usize - 1] = false;
        for (id, cuando) in &escenario.muertes {
            if *cuando == 0 {
                simulador.vivos[*id as usize - 1] = false;
            } else {
                simulador.agendar(*cuando, *id, Que::Muerte);
            }
        }
        for (id, deteccion) in ids.iter().zip(&escenario.deteccion) {
            if let Some(cuando) = deteccion {
                simulador.agendar(
                    *cuando,
                    *id,
                    Que::Evento(Evento::CaidaDetectada {
                        lider: escenario.lider_caido,
                    }),
                );
            }
        }
        simulador
    }

    /// Hace que la corrida imprima cada mensaje.
    pub fn con_traza(mut self) -> Self {
        self.traza = true;
        self
    }

    /// Agenda un suceso para un nodo.
    fn agendar(&mut self, tiempo: u64, destino: u32, que: Que<A::Mensaje>) {
        self.orden += 1;
        self.agenda.push(Programado {
            tiempo,
            orden: self.orden,
            destino,
            que,
        });
    }

    /// Imprime una línea de la traza con el instante en milisegundos.
    fn anotar(&self, texto: &str) {
        if self.traza {
            println!("{:>9.3} ms  {texto}", self.ahora as f64 / 1_000.0);
        }
    }

    /// Los nodos que seguían a `caido` lo notan después del silencio de latidos, cada uno en un
    /// momento distinto. Es el detector de caídas del sistema real.
    fn avisar_caida(&mut self, caido: u32, a: Option<u32>) {
        for i in 0..self.nodos.len() {
            let id = i as u32 + 1;
            let lo_sigue = matches!(self.lider_visto[i], Some((lider, _, _)) if lider == caido);
            if self.vivos[i] && lo_sigue && a.is_none_or(|a| a == id) {
                let cuando =
                    self.ahora + self.tiempos.silencio + self.azar.entre(0, VENTANA_DETECCION);
                self.agendar(
                    cuando,
                    id,
                    Que::Evento(Evento::CaidaDetectada { lider: caido }),
                );
            }
        }
    }

    /// Ejecuta las acciones que devolvió el nodo `de`.
    fn aplicar(&mut self, de: u32, acciones: Vec<Accion<A::Mensaje>>) {
        for accion in acciones {
            match accion {
                Accion::Enviar { a, mensaje } => {
                    let bytes = format!("{de} {mensaje}\n").len() as u64;
                    self.resultado.mensajes += 1;
                    self.resultado.bytes += bytes;
                    self.resultado.mensaje_mas_grande =
                        self.resultado.mensaje_mas_grande.max(bytes);
                    *self
                        .resultado
                        .por_tipo
                        .entry(A::tipo(&mensaje))
                        .or_insert(0) += 1;
                    self.anotar(&format!("{de} -> {a}  {mensaje}"));
                    let llega = self.ahora
                        + self
                            .azar
                            .entre(self.tiempos.latencia_min, self.tiempos.latencia_max);
                    self.agendar(
                        llega,
                        a,
                        Que::Entrega {
                            de,
                            mensaje,
                            enviado_en: self.ahora,
                        },
                    );
                }
                Accion::Programar { alarma, en } => {
                    let generacion = self.generaciones.entry((de, alarma)).or_insert(0);
                    *generacion += 1;
                    let generacion = *generacion;
                    self.agendar(self.ahora + en, de, Que::Alarma { alarma, generacion });
                }
                Accion::Cancelar { alarma } => {
                    *self.generaciones.entry((de, alarma)).or_insert(0) += 1;
                }
                Accion::EleccionIniciada { epoca } => {
                    self.resultado.elecciones += 1;
                    self.anotar(&format!("{de} inicia una elección, época {epoca}"));
                }
                Accion::Asumir { epoca } => {
                    self.anotar(&format!("{de} ASUME en la época {epoca}"));
                    if self
                        .asunciones
                        .iter()
                        .any(|(otra, nodo, _)| *otra == epoca && *nodo != de)
                    {
                        self.resultado.dos_lideres_en_una_epoca = true;
                    }
                    let prioridad = self.prioridades[de as usize - 1];
                    if (prioridad.epoca_ultima, prioridad.seq_ultima) < self.confirmado {
                        self.resultado.lider_sin_lo_confirmado = true;
                    }
                    self.asunciones.push((epoca, de, self.ahora));
                    self.lider_visto[de as usize - 1] = Some((de, epoca, self.ahora));
                }
                Accion::ReconocerLider { lider, epoca } => {
                    self.anotar(&format!("{de} reconoce a {lider}, época {epoca}"));
                    let ya_lo_seguia = matches!(
                        self.lider_visto[de as usize - 1],
                        Some((l, e, _)) if l == lider && e == epoca
                    );
                    if !ya_lo_seguia {
                        self.lider_visto[de as usize - 1] = Some((lider, epoca, self.ahora));
                    }
                    if !self.vivos[lider as usize - 1] {
                        self.avisar_caida(lider, Some(de));
                    }
                }
            }
        }
    }

    /// Corre hasta que no quede nada agendado y devuelve lo medido.
    pub fn correr(mut self) -> Resultado {
        while let Some(programado) = self.agenda.pop() {
            if programado.tiempo > LIMITE {
                break;
            }
            self.ahora = programado.tiempo;
            let destino = programado.destino;
            let i = destino as usize - 1;
            let evento = match programado.que {
                Que::Muerte => {
                    self.anotar(&format!("{destino} se cae"));
                    self.vivos[i] = false;
                    self.avisar_caida(destino, None);
                    continue;
                }
                Que::Alarma { alarma, generacion } => {
                    if !self.vivos[i]
                        || self.generaciones.get(&(destino, alarma)) != Some(&generacion)
                    {
                        continue;
                    }
                    self.anotar(&format!("{destino}: suena la alarma {alarma:?}"));
                    Evento::Alarma(alarma)
                }
                Que::Entrega {
                    de,
                    mensaje,
                    enviado_en,
                } => {
                    if !self.vivos[i] {
                        // el destinatario está caído: el emisor, si sigue vivo, se entera después
                        if self.vivos[de as usize - 1] {
                            let cuando = (enviado_en + self.tiempos.aviso_de_falla).max(self.ahora);
                            self.agendar(
                                cuando,
                                de,
                                Que::Evento(Evento::NoEntregado {
                                    a: destino,
                                    mensaje,
                                }),
                            );
                        }
                        continue;
                    }
                    Evento::Mensaje { de, mensaje }
                }
                Que::Evento(evento) => {
                    if !self.vivos[i] {
                        continue;
                    }
                    if let Evento::CaidaDetectada { lider } = &evento {
                        self.anotar(&format!("{destino} nota que {lider} no responde"));
                    }
                    evento
                }
            };
            let acciones = self.nodos[i].manejar(evento);
            self.aplicar(destino, acciones);
        }
        self.cerrar()
    }

    /// Determina el coordinador final y si todos los nodos vivos lo reconocen.
    fn cerrar(mut self) -> Resultado {
        let ultimo = self
            .asunciones
            .iter()
            .max_by_key(|(epoca, _, _)| *epoca)
            .copied();
        if let Some((epoca, lider, cuando)) = ultimo
            && self.vivos[lider as usize - 1]
        {
            self.resultado.lider = Some((lider, epoca));
            self.resultado.t_lider = Some(cuando);
            let mut ultimo_en_enterarse = cuando;
            let mut todos = true;
            for (i, visto) in self.lider_visto.iter().enumerate() {
                if !self.vivos[i] {
                    continue;
                }
                match visto {
                    Some((l, e, t)) if *l == lider && *e == epoca => {
                        ultimo_en_enterarse = ultimo_en_enterarse.max(*t);
                    }
                    _ => todos = false,
                }
            }
            if todos {
                self.resultado.t_todos = Some(ultimo_en_enterarse);
            }
        }
        self.resultado
    }
}
