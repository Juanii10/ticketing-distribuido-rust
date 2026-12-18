//! Un nodo del algoritmo Ring adaptado a un log replicado.
//!
//! Respecto del Ring de la clase cambian tres cosas: la lista lleva la prioridad de cada nodo
//! (qué tan completo tiene el log) y el coordinador es el de mayor prioridad, no el de mayor id;
//! la elección solo vale si la lista reúne a una mayoría; y cada elección lleva una época, que
//! cada nodo adopta al firmar la lista.

use crate::accion::Accion;
use crate::alarma::Alarma;
use crate::algoritmo::Algoritmo;
use crate::evento::Evento;
use crate::mensaje_anillo::MensajeAnillo;
use crate::prioridad::Prioridad;
use crate::rol_anillo::RolAnillo;
use crate::tiempos::Tiempos;
use std::collections::BTreeSet;

/// Acciones que devuelve un nodo del anillo.
type Acciones = Vec<Accion<MensajeAnillo>>;

/// Estado de un nodo del Ring adaptado.
pub struct NodoAnillo {
    /// Id de este nodo.
    id: u32,
    /// Ids de todos los nodos del cluster, ordenados: ese orden es el anillo.
    ids: Vec<u32>,
    /// Qué tan completo tiene el log este nodo.
    prioridad: Prioridad,
    /// Época más alta que vio.
    epoca: u64,
    /// Coordinador que conoce en esa época, si hay.
    lider: Option<u32>,
    /// Último coordinador que dejó de responder; viaja en `ELECTION`.
    reemplazado: Option<u32>,
    /// Nodos que sabe caídos: los saltea al buscar a su sucesor.
    caidos: BTreeSet<u32>,
    /// Rol actual.
    rol: RolAnillo,
    /// Si un mensaje que puso a circular todavía no volvió.
    circulando: bool,
    /// Cuánto espera que vuelva un mensaje que puso a circular.
    espera_vuelta: u64,
    /// Cuánto espera el `COORDINATOR` de una elección que firmó.
    espera_coordinador: u64,
}

impl NodoAnillo {
    /// Cantidad de nodos que forman mayoría.
    fn mayoria(&self) -> usize {
        self.ids.len() / 2 + 1
    }

    /// Época con la que este nodo iniciaría una elección: mayor que la actual y de ningún otro
    /// nodo, porque codifica su posición en la lista.
    fn epoca_siguiente(&self) -> u64 {
        let n = self.ids.len() as u64;
        let posicion = self.ids.iter().position(|id| *id == self.id).unwrap_or(0) as u64;
        (self.epoca / n + 1) * n + posicion
    }

    /// Sucesor en el anillo: el primero que sigue en el orden y no se sabe caído.
    fn sucesor(&self) -> Option<u32> {
        let n = self.ids.len();
        let posicion = self.ids.iter().position(|id| *id == self.id)?;
        (1..n)
            .map(|salto| self.ids[(posicion + salto) % n])
            .find(|id| !self.caidos.contains(id))
    }

    /// Pasa un mensaje al sucesor. Si no queda ningún otro nodo, el mensaje ya dio la vuelta.
    fn pasar(&mut self, mensaje: MensajeAnillo) -> Acciones {
        match self.sucesor() {
            Some(a) => vec![Accion::Enviar { a, mensaje }],
            None => match mensaje {
                MensajeAnillo::Election {
                    epoca,
                    iniciador,
                    lista,
                    ..
                } if iniciador == self.id
                    && epoca == self.epoca
                    && self.rol == RolAnillo::Iniciador =>
                {
                    self.cerrar_vuelta(epoca, lista)
                }
                MensajeAnillo::Coordinator { iniciador, .. } if iniciador == self.id => {
                    self.circulando = false;
                    vec![Accion::Cancelar {
                        alarma: Alarma::Vuelta,
                    }]
                }
                _ => Vec::new(),
            },
        }
    }

    /// Inicia una elección: toma una época nueva y pone a circular un `ELECTION` con su prioridad.
    fn iniciar(&mut self) -> Acciones {
        self.lider = None;
        self.epoca = self.epoca_siguiente();
        self.rol = RolAnillo::Iniciador;
        self.circulando = true;
        let mut acciones = vec![
            Accion::Cancelar {
                alarma: Alarma::Coordinador,
            },
            Accion::EleccionIniciada { epoca: self.epoca },
            Accion::Programar {
                alarma: Alarma::Vuelta,
                en: self.espera_vuelta,
            },
        ];
        acciones.extend(self.pasar(MensajeAnillo::Election {
            epoca: self.epoca,
            iniciador: self.id,
            caido: self.reemplazado,
            lista: vec![self.prioridad],
        }));
        acciones
    }

    /// El `ELECTION` que este nodo inició dio la vuelta. Si la lista reúne a una mayoría, el
    /// coordinador es el de mayor prioridad y se pone a circular el `COORDINATOR`; si no, la
    /// elección no vale y se reintenta más tarde.
    fn cerrar_vuelta(&mut self, epoca: u64, lista: Vec<Prioridad>) -> Acciones {
        let elegido = lista.iter().max().map(|prioridad| prioridad.id);
        let Some(lider) = elegido.filter(|_| lista.len() >= self.mayoria()) else {
            self.circulando = false;
            self.rol = RolAnillo::Participante;
            return vec![
                Accion::Cancelar {
                    alarma: Alarma::Vuelta,
                },
                Accion::Programar {
                    alarma: Alarma::Coordinador,
                    en: self.espera_coordinador,
                },
            ];
        };
        self.lider = Some(lider);
        let mut acciones = vec![Accion::Programar {
            alarma: Alarma::Vuelta,
            en: self.espera_vuelta,
        }];
        if lider == self.id {
            self.rol = RolAnillo::Lider;
            acciones.push(Accion::Asumir { epoca });
        } else {
            self.rol = RolAnillo::Seguidor;
            acciones.push(Accion::ReconocerLider { lider, epoca });
        }
        acciones.extend(self.pasar(MensajeAnillo::Coordinator {
            epoca,
            iniciador: self.id,
            lider,
            lista: lista.iter().map(|prioridad| prioridad.id).collect(),
        }));
        acciones
    }

    /// Llega un `ELECTION`. Si es el propio y dio la vuelta, se cierra. Si es de una época más
    /// nueva, el nodo la adopta, firma la lista y lo pasa. Si es de una época vieja, se descarta.
    fn recibir_election(
        &mut self,
        epoca: u64,
        iniciador: u32,
        caido: Option<u32>,
        mut lista: Vec<Prioridad>,
    ) -> Acciones {
        if let Some(caido) = caido.filter(|caido| *caido != self.id) {
            self.caidos.insert(caido);
            self.reemplazado = Some(caido);
        }
        if iniciador == self.id {
            return if epoca == self.epoca && self.rol == RolAnillo::Iniciador {
                self.cerrar_vuelta(epoca, lista)
            } else {
                Vec::new()
            };
        }
        if epoca <= self.epoca {
            return Vec::new();
        }
        self.epoca = epoca;
        self.lider = None;
        self.rol = RolAnillo::Participante;
        self.circulando = false;
        lista.push(self.prioridad);
        let mut acciones = vec![
            Accion::Cancelar {
                alarma: Alarma::Vuelta,
            },
            Accion::Programar {
                alarma: Alarma::Coordinador,
                en: self.espera_coordinador,
            },
        ];
        acciones.extend(self.pasar(MensajeAnillo::Election {
            epoca,
            iniciador,
            caido,
            lista,
        }));
        acciones
    }

    /// Llega un `COORDINATOR`. Si es el propio y dio la vuelta, termina. Si no, el nodo reconoce
    /// al coordinador (o asume, si es él) y lo pasa.
    fn recibir_coordinator(
        &mut self,
        epoca: u64,
        iniciador: u32,
        lider: u32,
        lista: Vec<u32>,
    ) -> Acciones {
        if epoca < self.epoca {
            return Vec::new();
        }
        if iniciador == self.id {
            self.circulando = false;
            return vec![Accion::Cancelar {
                alarma: Alarma::Vuelta,
            }];
        }
        if epoca == self.epoca && self.lider == Some(lider) {
            // ya lo había recibido: el iniciador cayó y nadie lo sacó del anillo. Se descarta
            // acá, porque si no daría vueltas para siempre
            return Vec::new();
        }
        self.epoca = epoca;
        self.lider = Some(lider);
        self.circulando = false;
        let mut acciones = vec![
            Accion::Cancelar {
                alarma: Alarma::Vuelta,
            },
            Accion::Cancelar {
                alarma: Alarma::Coordinador,
            },
        ];
        if lider == self.id {
            self.rol = RolAnillo::Lider;
            acciones.push(Accion::Asumir { epoca });
        } else {
            self.rol = RolAnillo::Seguidor;
            acciones.push(Accion::ReconocerLider { lider, epoca });
        }
        acciones.extend(self.pasar(MensajeAnillo::Coordinator {
            epoca,
            iniciador,
            lider,
            lista,
        }));
        acciones
    }

    /// Época de un mensaje.
    fn epoca_de(mensaje: &MensajeAnillo) -> u64 {
        match mensaje {
            MensajeAnillo::Election { epoca, .. } | MensajeAnillo::Coordinator { epoca, .. } => {
                *epoca
            }
        }
    }
}

impl Algoritmo for NodoAnillo {
    type Mensaje = MensajeAnillo;

    const NOMBRE: &'static str = "anillo";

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
        // una vuelta entera, más lo que se pierde esperando a cada nodo caído que se tolera
        let espera_vuelta = 2 * n * tiempos.latencia_max
            + (n.saturating_sub(1) / 2) * tiempos.aviso_de_falla
            + 10_000;
        NodoAnillo {
            id,
            ids,
            prioridad,
            epoca,
            lider: Some(lider),
            reemplazado: None,
            caidos: BTreeSet::new(),
            rol: if lider == id {
                RolAnillo::Lider
            } else {
                RolAnillo::Seguidor
            },
            circulando: false,
            espera_vuelta,
            espera_coordinador: 2 * espera_vuelta,
        }
    }

    fn manejar(&mut self, evento: Evento<MensajeAnillo>) -> Acciones {
        match evento {
            Evento::CaidaDetectada { lider } => {
                if lider != self.id {
                    self.caidos.insert(lider);
                }
                if self.lider == Some(lider) && self.rol == RolAnillo::Seguidor {
                    self.reemplazado = Some(lider);
                    self.iniciar()
                } else {
                    Vec::new()
                }
            }
            Evento::Mensaje { de, mensaje } => {
                self.caidos.remove(&de);
                match mensaje {
                    MensajeAnillo::Election {
                        epoca,
                        iniciador,
                        caido,
                        lista,
                    } => self.recibir_election(epoca, iniciador, caido, lista),
                    MensajeAnillo::Coordinator {
                        epoca,
                        iniciador,
                        lider,
                        lista,
                    } => self.recibir_coordinator(epoca, iniciador, lider, lista),
                }
            }
            Evento::NoEntregado { a, mensaje } => {
                // el sucesor no respondió: se lo saltea y el mensaje sigue por el siguiente
                self.caidos.insert(a);
                if NodoAnillo::epoca_de(&mensaje) < self.epoca {
                    Vec::new()
                } else {
                    self.pasar(mensaje)
                }
            }
            Evento::Alarma(Alarma::Vuelta) => {
                if self.circulando {
                    self.iniciar()
                } else {
                    Vec::new()
                }
            }
            Evento::Alarma(Alarma::Coordinador) => {
                if self.rol == RolAnillo::Participante {
                    self.iniciar()
                } else {
                    Vec::new()
                }
            }
            Evento::Alarma(Alarma::Respuestas) => Vec::new(),
        }
    }

    fn tipo(mensaje: &MensajeAnillo) -> &'static str {
        match mensaje {
            MensajeAnillo::Election { .. } => "ELECTION",
            MensajeAnillo::Coordinator { .. } => "COORDINATOR",
        }
    }
}
