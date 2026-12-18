//! Configuración del mock de mail a partir de los argumentos de línea de comandos.

use std::env;

/// Configuración del mock de mail.
pub struct Config {
    /// Puerto TCP donde escucha.
    pub puerto: u16,
    /// Porcentaje (0-100) de mensajes que fallan con `NO_DISPONIBLE`.
    pub prob_caida: u32,
    /// Latencia artificial por mensaje, en milisegundos.
    pub latencia_ms: u64,
    /// Ruta del log en disco donde se anota cada operación.
    pub log: String,
}

/// Convierte `valor` al tipo pedido, indicando el flag en el mensaje de error.
fn parsear<T: std::str::FromStr>(flag: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("valor inválido para {flag}: {valor}"))
}

impl Config {
    /// Lee `--puerto`, `--caida`, `--latencia-ms` y `--log` de los argumentos.
    pub fn desde_args() -> Result<Config, String> {
        let mut config = Config {
            puerto: 9001,
            prob_caida: 0,
            latencia_ms: 0,
            log: "datos/mail.log".to_string(),
        };
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            let valor = args
                .next()
                .ok_or_else(|| format!("falta el valor de {flag}"))?;
            match flag.as_str() {
                "--puerto" => config.puerto = parsear(&flag, &valor)?,
                "--caida" => config.prob_caida = parsear(&flag, &valor)?,
                "--latencia-ms" => config.latencia_ms = parsear(&flag, &valor)?,
                "--log" => config.log = valor,
                _ => return Err(format!("opción desconocida: {flag}")),
            }
        }
        if config.prob_caida > 100 {
            return Err("el porcentaje de caída debe estar entre 0 y 100".to_string());
        }
        Ok(config)
    }
}
