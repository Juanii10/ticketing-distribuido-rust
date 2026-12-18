//! Inventario que hace vencer las reservas que no se confirman a tiempo.
use crate::almacen_inventario::AlmacenInventario;
use crate::asiento_id::AsientoId;
use crate::error_inventario::ErrorInventario;
use crate::reserva_id::ReservaId;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Envuelve cualquier inventario y le agrega un plazo a cada reserva.
///
/// Una reserva vencida deja de existir: sus asientos vuelven a quedar libres y
/// confirmarla falla con `ReservaInexistente`. Hay que operar siempre a través de
/// este envoltorio, porque es quien conoce los plazos.
///
/// Quien logra sacar la reserva de `vencimientos` es el único que decide su destino
/// (confirmarla, liberarla o vencerla), así que dos hilos nunca se la disputan.
pub struct InventarioConVencimiento<A: AlmacenInventario> {
    /// Inventario real, que sabe qué asientos están libres.
    almacen: A,
    /// Cuánto dura una reserva antes de vencer.
    plazo: Duration,
    /// Momento en que vence cada reserva activa.
    vencimientos: Mutex<HashMap<ReservaId, Instant>>,
}

impl<A: AlmacenInventario> InventarioConVencimiento<A> {
    /// Envuelve un inventario; cada reserva dura `plazo` desde que se hace.
    pub fn nuevo(almacen: A, plazo: Duration) -> Self {
        InventarioConVencimiento {
            almacen,
            plazo,
            vencimientos: Mutex::new(HashMap::new()),
        }
    }

    /// Toma el candado de los vencimientos.
    fn bloquear(&self) -> MutexGuard<'_, HashMap<ReservaId, Instant>> {
        self.vencimientos
            .lock()
            .expect("el mutex de los vencimientos quedó envenenado")
    }

    /// Reserva los asientos y anota que la reserva vence `plazo` después de `ahora`.
    pub fn reservar_en(
        &self,
        reserva: ReservaId,
        asientos: &[AsientoId],
        ahora: Instant,
    ) -> Result<(), ErrorInventario> {
        self.almacen.reservar(reserva, asientos)?;
        self.bloquear().insert(reserva, ahora + self.plazo);
        Ok(())
    }

    /// Confirma la reserva si todavía no venció en el instante `ahora`.
    pub fn confirmar_en(
        &self,
        reserva: ReservaId,
        ahora: Instant,
    ) -> Result<Vec<AsientoId>, ErrorInventario> {
        let vencimiento = self.bloquear().remove(&reserva);
        match vencimiento {
            None => Err(ErrorInventario::ReservaInexistente(reserva)),
            Some(vence) if ahora >= vence => {
                self.almacen.liberar(reserva).ok();
                Err(ErrorInventario::ReservaInexistente(reserva))
            }
            Some(_) => self.almacen.confirmar(reserva),
        }
    }

    /// Libera todas las reservas que ya vencieron en el instante `ahora`.
    /// Devuelve cuáles liberó.
    pub fn vencer(&self, ahora: Instant) -> Vec<ReservaId> {
        let vencidas: Vec<ReservaId> = {
            let mut vencimientos = self.bloquear();
            let ids: Vec<ReservaId> = vencimientos
                .iter()
                .filter(|(_, vence)| **vence <= ahora)
                .map(|(&id, _)| id)
                .collect();
            for id in &ids {
                vencimientos.remove(id);
            }
            ids
        };
        vencidas
            .into_iter()
            .filter(|&id| self.almacen.liberar(id).is_ok())
            .collect()
    }
}

impl<A: AlmacenInventario> AlmacenInventario for InventarioConVencimiento<A> {
    fn sugerir(&self, cantidad: usize) -> Option<Vec<AsientoId>> {
        self.almacen.sugerir(cantidad)
    }

    fn reservar(&self, reserva: ReservaId, asientos: &[AsientoId]) -> Result<(), ErrorInventario> {
        self.reservar_en(reserva, asientos, Instant::now())
    }

    fn confirmar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        self.confirmar_en(reserva, Instant::now())
    }

    fn liberar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        let vencimiento = self.bloquear().remove(&reserva);
        match vencimiento {
            None => Err(ErrorInventario::ReservaInexistente(reserva)),
            Some(_) => self.almacen.liberar(reserva),
        }
    }

    fn libres(&self) -> usize {
        self.almacen.libres()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evento::Evento;
    use crate::inventario_global::InventarioGlobal;
    use crate::zona::Zona;

    /// Plazo de las reservas de prueba.
    const PLAZO: Duration = Duration::from_secs(60);

    /// Inventario de prueba: una zona de 2 filas por 3 asientos, con plazo de un minuto.
    fn inventario_de_prueba() -> InventarioConVencimiento<InventarioGlobal> {
        let evento = Evento::nuevo(1, "Final", vec![Zona::nueva(2, 3)]);
        InventarioConVencimiento::nuevo(InventarioGlobal::nuevo(evento), PLAZO)
    }

    /// Atajo para armar el identificador de un asiento de la zona 0.
    fn a(fila: u16, numero: u16) -> AsientoId {
        AsientoId::nuevo(0, fila, numero)
    }

    #[test]
    fn una_reserva_que_no_vencio_se_puede_confirmar() {
        let inventario = inventario_de_prueba();
        let t0 = Instant::now();
        inventario
            .reservar_en(ReservaId(1), &[a(0, 0)], t0)
            .unwrap();
        let justo_antes = t0 + PLAZO - Duration::from_millis(1);
        assert_eq!(
            inventario.confirmar_en(ReservaId(1), justo_antes),
            Ok(vec![a(0, 0)])
        );
        assert_eq!(inventario.libres(), 5);
    }

    #[test]
    fn confirmar_despues_del_plazo_falla_y_libera_los_asientos() {
        let inventario = inventario_de_prueba();
        let t0 = Instant::now();
        inventario
            .reservar_en(ReservaId(1), &[a(0, 0)], t0)
            .unwrap();
        assert_eq!(
            inventario.confirmar_en(ReservaId(1), t0 + PLAZO),
            Err(ErrorInventario::ReservaInexistente(ReservaId(1)))
        );
        assert_eq!(inventario.libres(), 6);
    }

    #[test]
    fn vencer_libera_solo_las_reservas_vencidas() {
        let inventario = inventario_de_prueba();
        let t0 = Instant::now();
        inventario
            .reservar_en(ReservaId(1), &[a(0, 0)], t0)
            .unwrap();
        let mas_tarde = t0 + Duration::from_secs(30);
        inventario
            .reservar_en(ReservaId(2), &[a(0, 1)], mas_tarde)
            .unwrap();
        assert_eq!(inventario.vencer(t0 + PLAZO), vec![ReservaId(1)]);
        assert_eq!(inventario.libres(), 5);
        assert_eq!(inventario.vencer(mas_tarde + PLAZO), vec![ReservaId(2)]);
        assert_eq!(inventario.libres(), 6);
    }

    #[test]
    fn una_reserva_confirmada_ya_no_vence() {
        let inventario = inventario_de_prueba();
        let t0 = Instant::now();
        inventario
            .reservar_en(ReservaId(1), &[a(0, 0)], t0)
            .unwrap();
        inventario.confirmar_en(ReservaId(1), t0).unwrap();
        assert_eq!(inventario.vencer(t0 + PLAZO * 2), Vec::<ReservaId>::new());
        assert_eq!(inventario.libres(), 5);
    }

    #[test]
    fn liberar_a_mano_cancela_el_vencimiento() {
        let inventario = inventario_de_prueba();
        let t0 = Instant::now();
        inventario
            .reservar_en(ReservaId(1), &[a(0, 0)], t0)
            .unwrap();
        assert_eq!(inventario.liberar(ReservaId(1)), Ok(vec![a(0, 0)]));
        assert_eq!(inventario.vencer(t0 + PLAZO), Vec::<ReservaId>::new());
        assert_eq!(
            inventario.liberar(ReservaId(1)),
            Err(ErrorInventario::ReservaInexistente(ReservaId(1)))
        );
    }

    #[test]
    fn un_pedido_rechazado_no_deja_vencimientos_pendientes() {
        let inventario = inventario_de_prueba();
        let t0 = Instant::now();
        inventario
            .reservar_en(ReservaId(1), &[a(0, 0)], t0)
            .unwrap();
        let rechazo = inventario.reservar_en(ReservaId(2), &[a(0, 0)], t0);
        assert_eq!(rechazo, Err(ErrorInventario::AsientoOcupado(a(0, 0))));
        assert_eq!(inventario.vencer(t0 + PLAZO), vec![ReservaId(1)]);
    }

    #[test]
    fn se_puede_usar_como_objeto_de_trait() {
        let almacen: Box<dyn AlmacenInventario> = Box::new(inventario_de_prueba());
        assert_eq!(almacen.libres(), 6);
    }
}
