//! Traza opcional de lo que hace el nodo paso a paso, para seguirlo desde la terminal.
//! Está apagada salvo que el nodo arranque con `--traza si`.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Id de este nodo, si la traza está activa.
static NODO: OnceLock<u32> = OnceLock::new();

/// Activa la traza de este proceso. Se llama a lo sumo una vez, al arrancar.
pub fn activar(id: u32) {
    let _ = NODO.set(id);
}

/// Si la traza está activa.
pub fn activa() -> bool {
    NODO.get().is_some()
}

/// Imprime un paso con la hora y el id del nodo, si la traza está activa. La hora va al
/// principio y con microsegundos, así las líneas de varios nodos se pueden ordenar juntas.
pub fn paso(texto: &str) {
    if let Some(id) = NODO.get() {
        println!("{} [nodo {id}] {texto}", hora());
    }
}

/// Hora del día en Argentina (UTC-3), como `HH:MM:SS.microsegundos`.
fn hora() -> String {
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    let del_dia = (micros / 1_000_000 + 86_400 - 3 * 3_600) % 86_400;
    format!(
        "{:02}:{:02}:{:02}.{:06}",
        del_dia / 3_600,
        del_dia % 3_600 / 60,
        del_dia % 60,
        micros % 1_000_000
    )
}

/// Anota un paso en la traza, con el mismo formato que `println!`. Si la traza está apagada no
/// arma el texto.
#[macro_export]
macro_rules! traza {
    ($($arg:tt)*) => {
        if $crate::traza::activa() {
            $crate::traza::paso(&format!($($arg)*));
        }
    };
}
