//! Tiempos de la red y de las esperas, en microsegundos de tiempo virtual.

/// Parámetros de tiempo comunes a los dos algoritmos.
#[derive(Clone, Copy, Debug)]
pub struct Tiempos {
    /// Latencia mínima de un mensaje.
    pub latencia_min: u64,
    /// Latencia máxima de un mensaje.
    pub latencia_max: u64,
    /// Tiempo sin respuesta a partir del cual un nodo da por perdido un pedido.
    pub silencio: u64,
    /// Cuánto tarda quien envía en enterarse de que el destinatario está caído. Si la falla es
    /// visible (la conexión se rechaza) es una ida y vuelta; si no, es todo el silencio.
    pub aviso_de_falla: u64,
}

impl Tiempos {
    /// Latencia entre 0,5 y 1,5 ms y silencio de 300 ms.
    pub fn nuevo(falla_visible: bool) -> Self {
        let (latencia_min, latencia_max, silencio) = (500, 1_500, 300_000);
        Tiempos {
            latencia_min,
            latencia_max,
            silencio,
            aviso_de_falla: if falla_visible {
                2 * latencia_max
            } else {
                silencio
            },
        }
    }
}
