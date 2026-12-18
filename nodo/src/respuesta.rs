//! Respuestas de un nodo a un comando de cliente, una línea por respuesta. Las que se dan los
//! nodos entre sí están en `respuesta_nodo`.

use crate::estado_reserva::EstadoReserva;
use crate::motivo_liberacion::MotivoLiberacion;
use crate::reserva::Reserva;
use crate::resumen_evento::ResumenEvento;
use analytics::resumen_ventas::ResumenVentas;
use inventario::asiento_id::AsientoId;
use std::fmt;

/// Respuesta a un comando de cliente.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Respuesta {
    /// El comando se procesó.
    Ok,
    /// Eventos en oferta con sus asientos libres.
    Eventos(Vec<ResumenEvento>),
    /// Asientos libres de un evento.
    Asientos(Vec<AsientoId>),
    /// Estado de una reserva: lo devuelve todo comando que la crea, la cambia o la consulta.
    Reserva {
        /// Id de la reserva.
        id: u64,
        /// Cuánto dura la reserva sin comprar, en milisegundos.
        duracion_ms: u64,
        /// Punto de la compra en el que está.
        estado: EstadoReserva,
        /// Asientos retenidos o vendidos.
        asientos: Vec<AsientoId>,
    },
    /// Analytics de un evento: entradas vendidas, ingresos y cuántas ya se usaron para entrar.
    Analytics {
        /// Entradas vendidas e ingresos.
        ventas: ResumenVentas,
        /// Entradas que ya pasaron por un molinete.
        ingresados: u64,
    },
    /// La entrada no existe: no se compró o su compra no se confirmó.
    EntradaInexistente,
    /// La entrada ya se usó para ingresar.
    EntradaYaUsada,
    /// El pedido del cliente no se puede cumplir; se informa el motivo.
    Rechazado(String),
    /// La escritura quedó anotada pero no llegó a una mayoría a tiempo. El resultado es
    /// incierto: puede confirmarse más tarde o descartarse si cambia el líder. El cliente tiene
    /// que consultar o reintentar con el mismo id.
    SinQuorum,
    /// Este nodo no es líder; se informa la dirección del líder si se conoce.
    NoLider(Option<String>),
    /// El comando no se entendió.
    ComandoInvalido,
}

/// Parsea un valor opcional escrito como `?` cuando no se conoce.
fn opcional<T: std::str::FromStr>(valor: &str) -> Result<Option<T>, String> {
    if valor == "?" {
        return Ok(None);
    }
    valor
        .parse()
        .map(Some)
        .map_err(|_| format!("valor inválido: {valor}"))
}

/// Convierte un campo numérico, nombrándolo en el error.
fn campo<T: std::str::FromStr>(nombre: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("{nombre} inválido: {valor}"))
}

/// Parsea un asiento escrito como `zona-fila-numero`.
fn asiento(texto: &str) -> Result<AsientoId, String> {
    let partes: Vec<&str> = texto.split('-').collect();
    let [zona, fila, numero] = partes.as_slice() else {
        return Err(format!("asiento inválido: {texto}"));
    };
    Ok(AsientoId::nuevo(
        campo("zona", zona)?,
        campo("fila", fila)?,
        campo("numero", numero)?,
    ))
}

/// Parsea una lista de asientos.
fn asientos(textos: &[&str]) -> Result<Vec<AsientoId>, String> {
    textos.iter().map(|t| asiento(t)).collect()
}

/// Parsea el estado de una reserva y devuelve cuántos tokens consumió (dos si trae motivo).
fn estado_reserva(partes: &[&str]) -> Result<(EstadoReserva, usize), String> {
    match partes {
        ["RESERVADA", ..] => Ok((EstadoReserva::Reservada, 1)),
        ["PREPARANDO", ..] => Ok((EstadoReserva::Preparando, 1)),
        ["CONFIRMADA", ..] => Ok((EstadoReserva::Confirmada, 1)),
        ["TERMINADA", ..] => Ok((EstadoReserva::Terminada, 1)),
        ["CANCELADA", motivo, ..] => Ok((
            EstadoReserva::Cancelada(MotivoLiberacion::parsear(motivo)?),
            2,
        )),
        _ => Err(format!("estado de reserva inválido: {partes:?}")),
    }
}

impl Respuesta {
    /// Arma la respuesta con el estado actual de una reserva.
    pub fn reserva(id: u64, reserva: &Reserva) -> Respuesta {
        Respuesta::Reserva {
            id,
            duracion_ms: reserva.duracion_ms,
            estado: reserva.estado,
            asientos: reserva.asientos.clone(),
        }
    }

    /// Parsea una línea de respuesta del protocolo.
    pub fn parsear(linea: &str) -> Result<Respuesta, String> {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        match partes.as_slice() {
            ["OK"] => Ok(Respuesta::Ok),
            ["OK", "EVENTOS", cantidad, resto @ ..] => {
                let cantidad: usize = campo("cantidad", cantidad)?;
                if resto.len() != cantidad * 3 {
                    return Err(format!("se esperaban {cantidad} eventos: {linea}"));
                }
                let eventos = resto
                    .chunks(3)
                    .map(|c| ResumenEvento::parsear(c[0], c[1], c[2]))
                    .collect::<Result<_, _>>()?;
                Ok(Respuesta::Eventos(eventos))
            }
            ["OK", "ASIENTOS", cantidad, resto @ ..] => {
                let cantidad: usize = campo("cantidad", cantidad)?;
                if resto.len() != cantidad {
                    return Err(format!("se esperaban {cantidad} asientos: {linea}"));
                }
                Ok(Respuesta::Asientos(asientos(resto)?))
            }
            ["OK", "RESERVA", id, duracion_ms, resto @ ..] => {
                let (estado, consumidos) = estado_reserva(resto)?;
                Ok(Respuesta::Reserva {
                    id: campo("id", id)?,
                    duracion_ms: campo("duracion_ms", duracion_ms)?,
                    estado,
                    asientos: asientos(&resto[consumidos..])?,
                })
            }
            ["OK", entradas, ingresos, ingresados] if entradas.starts_with("entradas=") => {
                Ok(Respuesta::Analytics {
                    ventas: ResumenVentas {
                        entradas: campo("entradas", entradas.trim_start_matches("entradas="))?,
                        ingresos: campo("ingresos", ingresos.trim_start_matches("ingresos="))?,
                    },
                    ingresados: campo("ingresados", ingresados.trim_start_matches("ingresados="))?,
                })
            }
            ["ERR", "ENTRADA_INEXISTENTE"] => Ok(Respuesta::EntradaInexistente),
            ["ERR", "ENTRADA_YA_USADA"] => Ok(Respuesta::EntradaYaUsada),
            ["ERR", "RECHAZADO", motivo @ ..] if !motivo.is_empty() => {
                Ok(Respuesta::Rechazado(motivo.join(" ")))
            }
            ["ERR", "SIN_QUORUM"] => Ok(Respuesta::SinQuorum),
            ["ERR", "NO_LIDER", direccion] => Ok(Respuesta::NoLider(opcional(direccion)?)),
            ["ERR", "COMANDO_INVALIDO"] => Ok(Respuesta::ComandoInvalido),
            _ => Err(format!("respuesta desconocida: {linea}")),
        }
    }
}

/// Escribe una lista de asientos separados por espacio, con un espacio delante de cada uno.
fn escribir_asientos(f: &mut fmt::Formatter<'_>, asientos: &[AsientoId]) -> fmt::Result {
    for asiento in asientos {
        write!(f, " {asiento}")?;
    }
    Ok(())
}

impl fmt::Display for Respuesta {
    /// Escribe la respuesta como la línea del protocolo, sin el salto de línea final.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Respuesta::Ok => write!(f, "OK"),
            Respuesta::Eventos(eventos) => {
                write!(f, "OK EVENTOS {}", eventos.len())?;
                for evento in eventos {
                    write!(f, " {evento}")?;
                }
                Ok(())
            }
            Respuesta::Asientos(asientos) => {
                write!(f, "OK ASIENTOS {}", asientos.len())?;
                escribir_asientos(f, asientos)
            }
            Respuesta::Reserva {
                id,
                duracion_ms,
                estado,
                asientos,
            } => {
                write!(f, "OK RESERVA {id} {duracion_ms} {estado}")?;
                escribir_asientos(f, asientos)
            }
            Respuesta::Analytics { ventas, ingresados } => {
                write!(f, "{} ingresados={ingresados}", ventas.respuesta())
            }
            Respuesta::EntradaInexistente => write!(f, "ERR ENTRADA_INEXISTENTE"),
            Respuesta::EntradaYaUsada => write!(f, "ERR ENTRADA_YA_USADA"),
            Respuesta::Rechazado(motivo) => write!(f, "ERR RECHAZADO {motivo}"),
            Respuesta::SinQuorum => write!(f, "ERR SIN_QUORUM"),
            Respuesta::NoLider(Some(direccion)) => write!(f, "ERR NO_LIDER {direccion}"),
            Respuesta::NoLider(None) => write!(f, "ERR NO_LIDER ?"),
            Respuesta::ComandoInvalido => write!(f, "ERR COMANDO_INVALIDO"),
        }
    }
}
