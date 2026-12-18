//! Configuración del generador de carga a partir de los argumentos de línea de comandos.

use std::env;

/// Configuración del generador de carga.
pub struct Config {
    /// Dirección `host:puerto` del servidor de validación.
    pub direccion: String,
    /// Cantidad de hilos (una conexión por hilo).
    pub hilos: usize,
    /// Cantidad de entradas válidas del servidor (`e0` ... `eN-1`).
    pub entradas: usize,
    /// Cuántas veces recorre cada hilo todas las entradas.
    pub rondas: usize,
}

/// Convierte `valor` al tipo pedido, indicando el flag en el mensaje de error.
fn parsear<T: std::str::FromStr>(flag: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("valor inválido para {flag}: {valor}"))
}

impl Config {
    /// Lee `--direccion`, `--hilos`, `--entradas` y `--rondas` de los argumentos.
    pub fn desde_args() -> Result<Config, String> {
        let mut config = Config {
            direccion: "127.0.0.1:9002".to_string(),
            hilos: 32,
            entradas: 1000,
            rondas: 5,
        };
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            let valor = args
                .next()
                .ok_or_else(|| format!("falta el valor de {flag}"))?;
            match flag.as_str() {
                "--direccion" => config.direccion = valor,
                "--hilos" => config.hilos = parsear(&flag, &valor)?,
                "--entradas" => config.entradas = parsear(&flag, &valor)?,
                "--rondas" => config.rondas = parsear(&flag, &valor)?,
                _ => return Err(format!("opción desconocida: {flag}")),
            }
        }
        if config.hilos == 0 || config.entradas == 0 || config.rondas == 0 {
            return Err("hilos, entradas y rondas deben ser mayores que 0".to_string());
        }
        Ok(config)
    }
}
