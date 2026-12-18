//! Un mes del calendario (UTC), para el reporte mensual de pagos.

use crate::fecha::Fecha;
use std::fmt;

/// Un mes de un año.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mes {
    /// Año, por ejemplo 2026.
    pub anio: i64,
    /// Mes, de 1 a 12.
    pub mes: u32,
}

impl Mes {
    /// Parsea `AAAA-MM`.
    pub fn parsear(texto: &str) -> Result<Mes, String> {
        let invalido = || format!("mes inválido (se espera AAAA-MM): {texto}");
        let (anio, mes) = texto.split_once('-').ok_or_else(invalido)?;
        let mes = Mes {
            anio: anio.parse().map_err(|_| invalido())?,
            mes: mes.parse().map_err(|_| invalido())?,
        };
        if !(1..=12).contains(&mes.mes) {
            return Err(invalido());
        }
        Ok(mes)
    }

    /// El mes de una fecha.
    pub fn de(fecha: Fecha) -> Mes {
        Mes {
            anio: fecha.anio,
            mes: fecha.mes,
        }
    }

    /// El mes anterior al de una fecha: es el que reporta el proceso mensual que corre el
    /// primer día del mes siguiente.
    pub fn anterior_a(fecha: Fecha) -> Mes {
        if fecha.mes == 1 {
            Mes {
                anio: fecha.anio - 1,
                mes: 12,
            }
        } else {
            Mes {
                anio: fecha.anio,
                mes: fecha.mes - 1,
            }
        }
    }

    /// Si un instante en milisegundos UNIX cae en este mes (UTC).
    pub fn contiene(&self, ms: u64) -> bool {
        Mes::de(Fecha::desde_ms(ms)) == *self
    }
}

impl fmt::Display for Mes {
    /// Escribe `AAAA-MM`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.anio, self.mes)
    }
}
