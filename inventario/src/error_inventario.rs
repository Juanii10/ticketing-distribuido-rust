//!Errores posibles al operar sobre el inventario de un evento
use crate::asiento_id::AsientoId;
use crate::reserva_id::ReservaId;

///Motivo por el que una operacion sobre el inventario fue rechazada
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrorInventario {
    ///El asiento no existe
    AsientoInexistente(AsientoId),
    ///El asiento ya esta reservado o vendido
    AsientoOcupado(AsientoId),
    ///El mismo asiento esta repetido en el pedido
    AsientoRepetido(AsientoId),
    ///No seleccionaron asientos en el pedido
    SinAsientos,
    ///Ya existe una reserva con ese id
    ReservaYaExiste(ReservaId),
    ///No existe una reserva activa con ese identificador.
    ReservaInexistente(ReservaId),
}

impl ErrorInventario {
    /// Código del protocolo con el que se le informa este error al cliente.
    ///
    /// Un asiento que no existe, repetido o un pedido vacío son pedidos mal formados
    /// (`PEDIDO_INVALIDO`). Una reserva que no existe es una que ya se confirmó, se canceló
    /// o venció, y se informa como `RESERVA_EXPIRADA`.
    pub fn codigo(&self) -> &'static str {
        match self {
            ErrorInventario::AsientoOcupado(_) => "ASIENTO_OCUPADO",
            ErrorInventario::ReservaInexistente(_) => "RESERVA_EXPIRADA",
            ErrorInventario::AsientoInexistente(_)
            | ErrorInventario::AsientoRepetido(_)
            | ErrorInventario::SinAsientos
            | ErrorInventario::ReservaYaExiste(_) => "PEDIDO_INVALIDO",
        }
    }

    /// Línea de respuesta completa del protocolo: `ERR <codigo>`.
    pub fn respuesta(&self) -> String {
        format!("ERR {}", self.codigo())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Códigos de error que el grupo acordó en el protocolo.
    const CODIGOS_DEL_PROTOCOLO: [&str; 8] = [
        "ASIENTO_OCUPADO",
        "RESERVA_EXPIRADA",
        "ENTRADA_INEXISTENTE",
        "ENTRADA_YA_USADA",
        "PAGO_RECHAZADO",
        "NO_DISPONIBLE",
        "NO_LIDER",
        "PEDIDO_INVALIDO",
    ];

    /// Un error de cada variante, para recorrerlos todos.
    fn todos_los_errores() -> [ErrorInventario; 6] {
        let asiento = AsientoId::nuevo(0, 0, 0);
        let reserva = ReservaId(1);
        [
            ErrorInventario::AsientoInexistente(asiento),
            ErrorInventario::AsientoOcupado(asiento),
            ErrorInventario::AsientoRepetido(asiento),
            ErrorInventario::SinAsientos,
            ErrorInventario::ReservaYaExiste(reserva),
            ErrorInventario::ReservaInexistente(reserva),
        ]
    }

    #[test]
    fn un_asiento_ocupado_se_informa_como_asiento_ocupado() {
        let error = ErrorInventario::AsientoOcupado(AsientoId::nuevo(2, 5, 13));
        assert_eq!(error.respuesta(), "ERR ASIENTO_OCUPADO");
    }

    #[test]
    fn una_reserva_inexistente_se_informa_como_reserva_expirada() {
        let error = ErrorInventario::ReservaInexistente(ReservaId(9));
        assert_eq!(error.respuesta(), "ERR RESERVA_EXPIRADA");
    }

    #[test]
    fn los_pedidos_mal_formados_se_informan_como_pedido_invalido() {
        let asiento = AsientoId::nuevo(0, 0, 0);
        assert_eq!(ErrorInventario::SinAsientos.codigo(), "PEDIDO_INVALIDO");
        assert_eq!(
            ErrorInventario::AsientoInexistente(asiento).codigo(),
            "PEDIDO_INVALIDO"
        );
        assert_eq!(
            ErrorInventario::AsientoRepetido(asiento).codigo(),
            "PEDIDO_INVALIDO"
        );
        assert_eq!(
            ErrorInventario::ReservaYaExiste(ReservaId(1)).codigo(),
            "PEDIDO_INVALIDO"
        );
    }

    #[test]
    fn todos_los_codigos_son_del_protocolo() {
        for error in todos_los_errores() {
            assert!(CODIGOS_DEL_PROTOCOLO.contains(&error.codigo()));
        }
    }
}
