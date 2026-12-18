//! Fecha de calendario (UTC), para filtrar el log por día y por mes sin crates externos.

use std::fmt;

/// Milisegundos en un día.
const MS_POR_DIA: u64 = 86_400_000;

/// Un día del calendario gregoriano, en UTC.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Fecha {
    /// Año, por ejemplo 2026.
    pub anio: i64,
    /// Mes, de 1 a 12.
    pub mes: u32,
    /// Día del mes, de 1 a 31.
    pub dia: u32,
}

impl Fecha {
    /// El día (UTC) de un instante en milisegundos UNIX. Usa el algoritmo de días civiles de
    /// Howard Hinnant: cuenta los días desde 1970-01-01 y los convierte en año, mes y día.
    pub fn desde_ms(ms: u64) -> Fecha {
        let dias = (ms / MS_POR_DIA) as i64 + 719_468;
        let era = dias.div_euclid(146_097);
        let dia_de_era = dias.rem_euclid(146_097);
        let anio_de_era =
            (dia_de_era - dia_de_era / 1_460 + dia_de_era / 36_524 - dia_de_era / 146_096) / 365;
        let dia_del_anio = dia_de_era - (365 * anio_de_era + anio_de_era / 4 - anio_de_era / 100);
        let mes_desde_marzo = (5 * dia_del_anio + 2) / 153;
        let dia = (dia_del_anio - (153 * mes_desde_marzo + 2) / 5 + 1) as u32;
        let mes = if mes_desde_marzo < 10 {
            mes_desde_marzo + 3
        } else {
            mes_desde_marzo - 9
        } as u32;
        let anio = anio_de_era + era * 400 + i64::from(mes <= 2);
        Fecha { anio, mes, dia }
    }

    /// Parsea `AAAA-MM-DD`.
    pub fn parsear(texto: &str) -> Result<Fecha, String> {
        let invalida = || format!("fecha inválida (se espera AAAA-MM-DD): {texto}");
        let partes: Vec<&str> = texto.split('-').collect();
        let [anio, mes, dia] = partes.as_slice() else {
            return Err(invalida());
        };
        let fecha = Fecha {
            anio: anio.parse().map_err(|_| invalida())?,
            mes: mes.parse().map_err(|_| invalida())?,
            dia: dia.parse().map_err(|_| invalida())?,
        };
        if !(1..=12).contains(&fecha.mes) || !(1..=31).contains(&fecha.dia) {
            return Err(invalida());
        }
        Ok(fecha)
    }

    /// El día anterior a un instante: es la fecha que reporta el proceso diario que corre
    /// pasada la medianoche.
    pub fn ayer(ahora_ms: u64) -> Fecha {
        Fecha::desde_ms(ahora_ms.saturating_sub(MS_POR_DIA))
    }
}

impl fmt::Display for Fecha {
    /// Escribe `AAAA-MM-DD`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.anio, self.mes, self.dia)
    }
}
