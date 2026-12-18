//! Lo que se mide en una corrida.

use std::collections::BTreeMap;

/// Mediciones y verificaciones de una elección simulada.
#[derive(Clone, Debug, Default)]
pub struct Resultado {
    /// Mensajes enviados, incluidos los que iban a un nodo caído.
    pub mensajes: u64,
    /// Bytes enviados, contando cada mensaje como una línea de texto.
    pub bytes: u64,
    /// Tamaño del mensaje más grande, en bytes.
    pub mensaje_mas_grande: u64,
    /// Mensajes enviados de cada tipo.
    pub por_tipo: BTreeMap<&'static str, u64>,
    /// Elecciones iniciadas entre todos los nodos.
    pub elecciones: u64,
    /// Coordinador final y su época, si lo hay.
    pub lider: Option<(u32, u64)>,
    /// Instante en que el coordinador final asumió, en microsegundos desde la primera detección.
    pub t_lider: Option<u64>,
    /// Instante en que el último nodo vivo reconoció al coordinador final.
    pub t_todos: Option<u64>,
    /// Si en alguna época asumieron dos nodos distintos.
    pub dos_lideres_en_una_epoca: bool,
    /// Si asumió un nodo al que le faltaba algo de lo confirmado.
    pub lider_sin_lo_confirmado: bool,
}

impl Resultado {
    /// Si la elección terminó bien: un coordinador vivo que todos los vivos reconocen, con todo
    /// lo confirmado y sin dos coordinadores en una misma época.
    pub fn correcto(&self) -> bool {
        self.t_todos.is_some() && !self.dos_lideres_en_una_epoca && !self.lider_sin_lo_confirmado
    }
}
