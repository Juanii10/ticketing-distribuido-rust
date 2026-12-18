//! Un nodo del algoritmo Bully adaptado a un log replicado.
//!
//! Respecto del Bully de la clase cambian tres cosas: gana el de log más completo y no el de
//! mayor id (el id solo desempata); para ganar hace falta la aceptación explícita de una mayoría
//! y no alcanza con que nadie responda; y cada elección lleva una época, que ordena a los
//! coordinadores en el tiempo.

use crate::accion::Accion;
use crate::alarma::Alarma;
use crate::algoritmo::Algoritmo;
use crate::evento::Evento;
use crate::mensaje_bully::MensajeBully;
use crate::prioridad::Prioridad;
use crate::rol_bully::RolBully;
use crate::tiempos::Tiempos;
use std::collections::BTreeSet;

/// Acciones que devuelve un nodo de Bully.
type Acciones = Vec<Accion<MensajeBully>>;

/// Estado de un nodo del Bully adaptado.
pub struct NodoBully {
    /// Id de este nodo.
    id: u32,
    /// Ids de todos los nodos del cluster, ordenados.
    ids: Vec<u32>,
    /// Qué tan completo tiene el log este nodo.
    prioridad: Prioridad,
    /// Época más alta que vio.
    epoca: u64,
    /// Coordinador que conoce en esa época, si hay.
    lider: Option<u32>,
    /// Último coordinador que dejó de responder; viaja en `ELECTION`.
    reemplazado: Option<u32>,
    /// Nodos que sabe caídos: no les manda `ELECTION` ni espera su respuesta.
    caidos: BTreeSet<u32>,
    /// Rol actual.
    rol: RolBully,
    /// Quiénes lo aceptaron en la elección en curso, contándose a sí mismo.
    aceptaron: BTreeSet<u32>,
    /// De quiénes todavía espera respuesta en la elección en curso.
    esperados: BTreeSet<u32>,
    /// Cuánto espera las respuestas a su `ELECTION`.
    espera_respuestas: u64,
    /// Cuánto espera el `COORDINATOR` de otro antes de postularse de nuevo.
    espera_coordinador: u64,
}

impl NodoBully {
    /// Cantidad de nodos que forman mayoría.
    fn mayoria(&self) -> usize {
        self.ids.len() / 2 + 1
    }

    /// Época con la que este nodo se postularía: mayor que la actual y de ningún otro nodo,
    /// porque codifica su posición en la lista.
    fn epoca_siguiente(&self) -> u64 {
        let n = self.ids.len() as u64;
        let posicion = self.ids.iter().position(|id| *id == self.id).unwrap_or(0) as u64;
        (self.epoca / n + 1) * n + posicion
    }

    /// Se postula: toma una época nueva y manda `ELECTION` a todos los que no sabe caídos.
    fn iniciar_eleccion(&mut self) -> Acciones {
        self.lider = None;
        self.epoca = self.epoca_siguiente();
        self.rol = RolBully::Candidato;
        self.aceptaron = BTreeSet::from([self.id]);
        self.esperados = self
            .ids
            .iter()
            .copied()
            .filter(|id| *id != self.id && !self.caidos.contains(id))
            .collect();
        let mut acciones = vec![
            Accion::Cancelar {
                alarma: Alarma::Coordinador,
            },
            Accion::EleccionIniciada { epoca: self.epoca },
        ];
        for a in &self.esperados {
            acciones.push(Accion::Enviar {
                a: *a,
                mensaje: MensajeBully::Election {
                    epoca: self.epoca,
                    prioridad: self.prioridad,
                    caido: self.reemplazado,
                },
            });
        }
        acciones.push(Accion::Programar {
            alarma: Alarma::Respuestas,
            en: self.espera_respuestas,
        });
        acciones.extend(self.evaluar());
        acciones
    }

    /// Si ya respondieron todos los que esperaba y lo aceptó una mayoría, asume sin esperar la
    /// alarma.
    fn evaluar(&mut self) -> Acciones {
        if self.rol == RolBully::Candidato
            && self.esperados.is_empty()
            && self.aceptaron.len() >= self.mayoria()
        {
            self.asumir()
        } else {
            Vec::new()
        }
    }

    /// Pasa a ser coordinador y lo anuncia.
    fn asumir(&mut self) -> Acciones {
        self.rol = RolBully::Lider;
        self.lider = Some(self.id);
        let mut acciones = vec![
            Accion::Cancelar {
                alarma: Alarma::Respuestas,
            },
            Accion::Cancelar {
                alarma: Alarma::Coordinador,
            },
            Accion::Asumir { epoca: self.epoca },
        ];
        for a in self.ids.iter().filter(|id| **id != self.id) {
            if !self.caidos.contains(a) {
                acciones.push(Accion::Enviar {
                    a: *a,
                    mensaje: MensajeBully::Coordinator { epoca: self.epoca },
                });
            }
        }
        acciones
    }

    /// Deja de postularse o de seguir a alguien y espera el anuncio de otro.
    fn esperar_coordinador(&mut self) -> Acciones {
        self.lider = None;
        self.rol = RolBully::EsperandoCoordinador;
        vec![
            Accion::Cancelar {
                alarma: Alarma::Respuestas,
            },
            Accion::Programar {
                alarma: Alarma::Coordinador,
                en: self.espera_coordinador,
            },
        ]
    }

    /// Reconoce a `lider` como coordinador de la época `epoca`.
    fn seguir(&mut self, lider: u32, epoca: u64) -> Acciones {
        self.epoca = epoca;
        self.lider = Some(lider);
        self.rol = RolBully::Seguidor;
        vec![
            Accion::Cancelar {
                alarma: Alarma::Respuestas,
            },
            Accion::Cancelar {
                alarma: Alarma::Coordinador,
            },
            Accion::ReconocerLider { lider, epoca },
        ]
    }

    /// Llega el `ELECTION` de `de`. Si su log es más completo, lo acepta; si no, le contesta `OK`
    /// y sigue la elección él, con una época mayor.
    fn recibir_election(
        &mut self,
        de: u32,
        epoca: u64,
        prioridad: Prioridad,
        caido: Option<u32>,
    ) -> Acciones {
        self.caidos.remove(&de);
        if let Some(caido) = caido.filter(|caido| *caido != self.id) {
            self.caidos.insert(caido);
            self.reemplazado = Some(caido);
        }
        if epoca < self.epoca {
            return vec![Accion::Enviar {
                a: de,
                mensaje: MensajeBully::EpocaVieja {
                    epoca: self.epoca,
                    lider: self.lider,
                },
            }];
        }
        self.epoca = epoca;
        if prioridad > self.prioridad {
            let mut acciones = self.esperar_coordinador();
            acciones.push(Accion::Enviar {
                a: de,
                mensaje: MensajeBully::Acepto { epoca },
            });
            acciones
        } else {
            let mut acciones = vec![Accion::Enviar {
                a: de,
                mensaje: MensajeBully::Ok { epoca },
            }];
            acciones.extend(self.iniciar_eleccion());
            acciones
        }
    }

    /// Llega una respuesta `EPOCA_VIEJA`: este nodo estaba atrasado. Adopta la época y, si la
    /// respuesta nombra a un coordinador, lo sigue.
    fn recibir_epoca_vieja(&mut self, epoca: u64, lider: Option<u32>) -> Acciones {
        if epoca <= self.epoca {
            return Vec::new();
        }
        self.epoca = epoca;
        match lider {
            Some(lider) if lider != self.id => self.seguir(lider, epoca),
            _ => self.esperar_coordinador(),
        }
    }

    /// Procesa un mensaje de otro nodo.
    fn recibir(&mut self, de: u32, mensaje: MensajeBully) -> Acciones {
        match mensaje {
            MensajeBully::Election {
                epoca,
                prioridad,
                caido,
            } => self.recibir_election(de, epoca, prioridad, caido),
            MensajeBully::Acepto { epoca } => {
                if self.rol == RolBully::Candidato && epoca == self.epoca {
                    self.aceptaron.insert(de);
                    self.esperados.remove(&de);
                    self.evaluar()
                } else {
                    Vec::new()
                }
            }
            MensajeBully::Ok { epoca } => {
                if self.rol == RolBully::Candidato && epoca == self.epoca {
                    self.esperar_coordinador()
                } else {
                    Vec::new()
                }
            }
            MensajeBully::Coordinator { epoca } => {
                if epoca < self.epoca {
                    vec![Accion::Enviar {
                        a: de,
                        mensaje: MensajeBully::EpocaVieja {
                            epoca: self.epoca,
                            lider: self.lider,
                        },
                    }]
                } else {
                    self.seguir(de, epoca)
                }
            }
            MensajeBully::EpocaVieja { epoca, lider } => self.recibir_epoca_vieja(epoca, lider),
        }
    }
}

impl Algoritmo for NodoBully {
    type Mensaje = MensajeBully;

    const NOMBRE: &'static str = "bully";

    fn nuevo(
        id: u32,
        ids: &[u32],
        prioridad: Prioridad,
        epoca: u64,
        lider: u32,
        tiempos: Tiempos,
    ) -> Self {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        let n = ids.len() as u64;
        NodoBully {
            id,
            ids,
            prioridad,
            epoca,
            lider: Some(lider),
            reemplazado: None,
            caidos: BTreeSet::new(),
            rol: if lider == id {
                RolBully::Lider
            } else {
                RolBully::Seguidor
            },
            aceptaron: BTreeSet::new(),
            esperados: BTreeSet::new(),
            espera_respuestas: tiempos.silencio,
            espera_coordinador: 2 * tiempos.silencio + 2 * n * tiempos.latencia_max,
        }
    }

    fn manejar(&mut self, evento: Evento<MensajeBully>) -> Acciones {
        match evento {
            Evento::CaidaDetectada { lider } => {
                if lider != self.id {
                    self.caidos.insert(lider);
                }
                if self.lider == Some(lider) && self.rol == RolBully::Seguidor {
                    self.reemplazado = Some(lider);
                    self.iniciar_eleccion()
                } else {
                    Vec::new()
                }
            }
            Evento::Mensaje { de, mensaje } => self.recibir(de, mensaje),
            Evento::NoEntregado { a, mensaje } => {
                self.caidos.insert(a);
                match mensaje {
                    MensajeBully::Election { epoca, .. }
                        if self.rol == RolBully::Candidato && epoca == self.epoca =>
                    {
                        self.esperados.remove(&a);
                        self.evaluar()
                    }
                    _ => Vec::new(),
                }
            }
            Evento::Alarma(Alarma::Respuestas) => {
                if self.rol != RolBully::Candidato {
                    Vec::new()
                } else if self.aceptaron.len() >= self.mayoria() {
                    self.asumir()
                } else {
                    self.esperar_coordinador()
                }
            }
            Evento::Alarma(Alarma::Coordinador) => {
                if self.rol == RolBully::EsperandoCoordinador {
                    self.iniciar_eleccion()
                } else {
                    Vec::new()
                }
            }
            Evento::Alarma(Alarma::Vuelta) => Vec::new(),
        }
    }

    fn tipo(mensaje: &MensajeBully) -> &'static str {
        match mensaje {
            MensajeBully::Election { .. } => "ELECTION",
            MensajeBully::Acepto { .. } => "ACEPTO",
            MensajeBully::Ok { .. } => "OK",
            MensajeBully::Coordinator { .. } => "COORDINATOR",
            MensajeBully::EpocaVieja { .. } => "EPOCA_VIEJA",
        }
    }
}
