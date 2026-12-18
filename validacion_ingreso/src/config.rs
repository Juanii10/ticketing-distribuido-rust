//! Configuración del servidor de validación a partir de los argumentos de línea de comandos.

use crate::estrategia::Estrategia;
use std::env;

/// Configuración del servidor de validación de ingreso.
pub struct Config {
    /// Puerto TCP donde escucha.
    pub puerto: u16,
    /// Estrategia de almacenamiento.
    pub estrategia: Estrategia,
    /// Cantidad de entradas válidas (`e0`, `e1`, ...) con las que arranca.
    pub entradas: usize,
    /// Cantidad de particiones, usada solo por la estrategia particionada.
    pub particiones: usize,
}

/// Convierte `valor` al tipo pedido, indicando el flag en el mensaje de error.
fn parsear<T: std::str::FromStr>(flag: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("valor inválido para {flag}: {valor}"))
}

impl Config {
    /// Lee `--puerto`, `--estrategia`, `--entradas` y `--particiones` de los argumentos.
    pub fn desde_args() -> Result<Config, String> {
        let mut config = Config {
            puerto: 9002,
            estrategia: Estrategia::Global,
            entradas: 1000,
            particiones: 16,
        };
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            let valor = args
                .next()
                .ok_or_else(|| format!("falta el valor de {flag}"))?;
            match flag.as_str() {
                "--puerto" => config.puerto = parsear(&flag, &valor)?,
                "--entradas" => config.entradas = parsear(&flag, &valor)?,
                "--particiones" => config.particiones = parsear(&flag, &valor)?,
                "--estrategia" => {
                    config.estrategia = match valor.as_str() {
                        "global" => Estrategia::Global,
                        "particionado" => Estrategia::Particionado,
                        "actores" => Estrategia::Actores,
                        _ => return Err(format!("estrategia desconocida: {valor}")),
                    }
                }
                _ => return Err(format!("opción desconocida: {flag}")),
            }
        }
        Ok(config)
    }
}
