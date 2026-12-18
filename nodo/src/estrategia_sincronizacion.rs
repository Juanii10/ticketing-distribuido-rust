//! Cómo el líder le manda a una réplica atrasada las entradas que le faltan. Las alternativas
//! conviven detrás de un flag para medirlas con el mismo atraso.

use std::fmt;

/// Estrategia de puesta al día de una réplica.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EstrategiaSincronizacion {
    /// Cada entrada en un `REPLICAR` propio, con su confirmación.
    UnoPorUno,
    /// Las entradas de a grupos de hasta N en un `LOTE`, con una confirmación por lote.
    Lote(usize),
}

impl EstrategiaSincronizacion {
    /// Parsea el valor del flag: `uno`, `lote` o `lote:N`.
    pub fn parsear(texto: &str) -> Result<EstrategiaSincronizacion, String> {
        match texto.split_once(':') {
            None if texto == "uno" => Ok(EstrategiaSincronizacion::UnoPorUno),
            None if texto == "lote" => Ok(EstrategiaSincronizacion::Lote(100)),
            Some(("lote", n)) => match n.parse() {
                Ok(n) if n > 0 => Ok(EstrategiaSincronizacion::Lote(n)),
                _ => Err(format!("tamaño de lote inválido: {n}")),
            },
            _ => Err(format!("estrategia de sincronización desconocida: {texto}")),
        }
    }
}

impl fmt::Display for EstrategiaSincronizacion {
    /// Escribe la estrategia como se pasa en el flag.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EstrategiaSincronizacion::UnoPorUno => write!(f, "uno"),
            EstrategiaSincronizacion::Lote(n) => write!(f, "lote:{n}"),
        }
    }
}
