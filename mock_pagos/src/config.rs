//! Configuración del mock de pagos a partir de los argumentos de línea de comandos.
use std::env;

/// Configuración del mock de pagos, leída de la línea de comandos.
pub struct Config {
    /// Puerto TCP donde escucha.
    pub puerto: u16,
    /// Porcentaje (0-100) de operaciones nuevas que se rechazan en el `PREPARE`.
    pub prob_rechazo: u32,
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
    /// Lee `--puerto`, `--rechazo`, `--caida`, `--latencia-ms` y `--log` de los argumentos.
    pub fn desde_args() -> Result<Config, String> {
        let mut config = Config {
            puerto: 9000,
            prob_rechazo: 0,
            prob_caida: 0,
            latencia_ms: 0,
            log: "datos/pagos.log".to_string(),
        };
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            let valor = args
                .next()
                .ok_or_else(|| format!("falta el valor de {flag}"))?;
            match flag.as_str() {
                "--puerto" => config.puerto = parsear(&flag, &valor)?,
                "--rechazo" => config.prob_rechazo = parsear(&flag, &valor)?,
                "--caida" => config.prob_caida = parsear(&flag, &valor)?,
                "--latencia-ms" => config.latencia_ms = parsear(&flag, &valor)?,
                "--log" => config.log = valor,
                _ => return Err(format!("opción desconocida: {flag}")),
            }
        }
        if config.prob_rechazo > 100 || config.prob_caida > 100 {
            return Err("los porcentajes deben estar entre 0 y 100".to_string());
        }
        Ok(config)
    }
}
