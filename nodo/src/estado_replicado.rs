//! El estado de ventas que todos los nodos mantienen igual aplicando el log en orden:
//! el inventario de cada evento y el punto de la compra en que está cada reserva.

use crate::entrada_id::EntradaId;
use crate::error_aplicar::ErrorAplicar;
use crate::estado_reserva::EstadoReserva;
use crate::motivo_liberacion::MotivoLiberacion;
use crate::operacion::Operacion;
use crate::pago::Pago;
use crate::reserva::Reserva;
use analytics::resumen_ventas::ResumenVentas;
use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::reserva_id::ReservaId;
use std::collections::{BTreeMap, HashMap};

/// Estado replicado de un nodo. Solo cambia por `aplicar`, que es determinista:
/// no mira el reloj ni decide nada, así todos los nodos llegan al mismo estado.
pub struct EstadoReplicado {
    /// Eventos en oferta, por id.
    eventos: BTreeMap<u32, Evento>,
    /// Todas las reservas que pasaron por el log, por id.
    reservas: BTreeMap<u64, Reserva>,
    /// Qué reserva creó cada id de pedido, para responder igual a un `RESERVAR` repetido.
    pedidos_reserva: HashMap<String, u64>,
    /// Qué reserva usó cada `operacion_id`, para responder igual a un `COMPRAR` repetido.
    operaciones: HashMap<String, u64>,
    /// Entradas que ya se usaron para ingresar, cada una con el id del pedido que la usó, para
    /// responder igual a un `VALIDAR` repetido.
    usadas: HashMap<EntradaId, String>,
    /// Entradas vendidas e ingresos de cada evento, actualizados con el commit de cada compra.
    ventas: BTreeMap<u32, ResumenVentas>,
    /// Entradas de cada evento que ya se usaron para ingresar.
    ingresados: BTreeMap<u32, u64>,
}

impl EstadoReplicado {
    /// Estado inicial con todos los asientos de los eventos libres.
    pub fn nuevo(eventos: Vec<Evento>) -> Self {
        EstadoReplicado {
            eventos: eventos.into_iter().map(|e| (e.id(), e)).collect(),
            reservas: BTreeMap::new(),
            pedidos_reserva: HashMap::new(),
            operaciones: HashMap::new(),
            usadas: HashMap::new(),
            ventas: BTreeMap::new(),
            ingresados: BTreeMap::new(),
        }
    }

    /// Eventos en oferta, en orden de id.
    pub fn eventos(&self) -> impl Iterator<Item = &Evento> {
        self.eventos.values()
    }

    /// Un evento por id.
    pub fn evento(&self, id: u32) -> Option<&Evento> {
        self.eventos.get(&id)
    }

    /// Una reserva por id.
    pub fn reserva(&self, id: u64) -> Option<&Reserva> {
        self.reservas.get(&id)
    }

    /// La reserva que creó el `RESERVAR` con ese id de pedido, si ya se aplicó.
    pub fn reserva_por_pedido(&self, id_pedido: &str) -> Option<(u64, &Reserva)> {
        let id = *self.pedidos_reserva.get(id_pedido)?;
        self.reservas.get(&id).map(|reserva| (id, reserva))
    }

    /// La reserva que usó un `operacion_id`, si alguna lo hizo.
    pub fn reserva_por_operacion(&self, operacion_id: &str) -> Option<(u64, &Reserva)> {
        let id = *self.operaciones.get(operacion_id)?;
        self.reservas.get(&id).map(|reserva| (id, reserva))
    }

    /// Si la entrada existe: la venta de su reserva está hecha e incluye ese asiento.
    pub fn entrada_existe(&self, entrada: &EntradaId) -> bool {
        self.reserva(entrada.reserva)
            .is_some_and(|r| r.estado.vendida() && r.asientos.contains(&entrada.asiento))
    }

    /// Si la entrada ya se usó para ingresar.
    pub fn entrada_usada(&self, entrada: &EntradaId) -> bool {
        self.usadas.contains_key(entrada)
    }

    /// El id del pedido con el que se usó la entrada, si ya se usó.
    pub fn pedido_que_uso(&self, entrada: &EntradaId) -> Option<&str> {
        self.usadas.get(entrada).map(String::as_str)
    }

    /// Entradas vendidas e ingresos acumulados de un evento; en cero si todavía no vendió nada.
    pub fn ventas(&self, evento: u32) -> ResumenVentas {
        self.ventas.get(&evento).copied().unwrap_or_default()
    }

    /// Cuántas entradas de un evento ya se usaron para ingresar.
    pub fn ingresados(&self, evento: u32) -> u64 {
        self.ingresados.get(&evento).copied().unwrap_or(0)
    }

    /// Compras a medias que el líder tiene que seguir, en orden de id de reserva: las que están
    /// en la fase 1 y las que ya se decidieron, por el commit o por el abort, y todavía no
    /// terminaron.
    pub fn pendientes(&self) -> Vec<u64> {
        self.reservas
            .iter()
            .filter(|(_, r)| r.estado == EstadoReserva::Preparando || r.falta_terminar)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Reservas que siguen solo reservadas, cada una con su duración en milisegundos, en orden
    /// de id. Son las que pueden vencer. Acá no se sabe cuáles vencieron: eso lo cuenta el líder
    /// con su reloj, y este estado no mira ninguno.
    pub fn reservadas(&self) -> Vec<(u64, u64)> {
        self.reservas
            .iter()
            .filter(|(_, r)| r.estado == EstadoReserva::Reservada)
            .map(|(id, r)| (*id, r.duracion_ms))
            .collect()
    }

    /// Aplica una operación del log. Si falla, el estado queda como estaba.
    pub fn aplicar(&mut self, operacion: &Operacion) -> Result<(), ErrorAplicar> {
        match operacion {
            Operacion::Reservar {
                id_pedido,
                evento,
                reserva,
                duracion_ms,
                asientos,
            } => self.reservar(id_pedido, *evento, *reserva, *duracion_ms, asientos),
            Operacion::Preparar {
                reserva,
                operacion_id,
                email,
                monto,
                ..
            } => self.preparar(*reserva, operacion_id, email, *monto),
            Operacion::Confirmar { reserva, .. } => self.confirmar(*reserva),
            Operacion::Abortar { reserva } => self.abortar(*reserva),
            Operacion::Terminar { reserva } => self.terminar(*reserva),
            Operacion::Liberar { reserva, motivo } => self.liberar(*reserva, *motivo),
            Operacion::Validar {
                id_pedido,
                reserva,
                asiento,
            } => self.validar(
                id_pedido,
                EntradaId {
                    reserva: *reserva,
                    asiento: *asiento,
                },
            ),
            Operacion::Vacia => Ok(()),
        }
    }

    /// Retiene los asientos, da de alta la reserva y recuerda qué id de pedido la creó.
    fn reservar(
        &mut self,
        id_pedido: &str,
        evento: u32,
        reserva: u64,
        duracion_ms: u64,
        asientos: &[AsientoId],
    ) -> Result<(), ErrorAplicar> {
        if self.reservas.contains_key(&reserva) {
            return Err(ErrorAplicar::ReservaYaExiste(reserva));
        }
        if self.pedidos_reserva.contains_key(id_pedido) {
            return Err(ErrorAplicar::PedidoRepetido(id_pedido.to_string()));
        }
        let ev = self
            .eventos
            .get_mut(&evento)
            .ok_or(ErrorAplicar::EventoInexistente(evento))?;
        ev.reservar(ReservaId(reserva), asientos)?;
        self.reservas.insert(
            reserva,
            Reserva {
                evento,
                duracion_ms,
                asientos: asientos.to_vec(),
                estado: EstadoReserva::Reservada,
                pago: None,
                falta_terminar: false,
            },
        );
        self.pedidos_reserva.insert(id_pedido.to_string(), reserva);
        Ok(())
    }

    /// Registra los datos de la compra y pasa la reserva a `Preparando`.
    fn preparar(
        &mut self,
        reserva: u64,
        operacion_id: &str,
        email: &str,
        monto: u64,
    ) -> Result<(), ErrorAplicar> {
        if self.operaciones.contains_key(operacion_id) {
            return Err(ErrorAplicar::OperacionRepetida(operacion_id.to_string()));
        }
        let r = self.reserva_en(reserva, EstadoReserva::Reservada)?;
        r.estado = EstadoReserva::Preparando;
        r.pago = Some(Pago {
            operacion_id: operacion_id.to_string(),
            email: email.to_string(),
            monto,
        });
        self.operaciones.insert(operacion_id.to_string(), reserva);
        Ok(())
    }

    /// El commit de la compra: vende los asientos y cuenta la venta. Queda por terminar.
    fn confirmar(&mut self, reserva: u64) -> Result<(), ErrorAplicar> {
        let r = self.reserva_en(reserva, EstadoReserva::Preparando)?;
        let (evento, entradas) = (r.evento, r.asientos.len() as u64);
        let monto = r.pago.as_ref().map_or(0, |p| p.monto);
        self.evento_mut(evento)?.confirmar(ReservaId(reserva))?;
        let r = self.reserva_en(reserva, EstadoReserva::Preparando)?;
        r.estado = EstadoReserva::Confirmada;
        r.falta_terminar = true;
        let ventas = self.ventas.entry(evento).or_default();
        ventas.entradas += entradas;
        ventas.ingresos += monto;
        Ok(())
    }

    /// El abort de la compra: devuelve los asientos a libres. Queda por terminar, porque pagos
    /// y mail todavía tienen que deshacer lo que hubieran reservado.
    fn abortar(&mut self, reserva: u64) -> Result<(), ErrorAplicar> {
        let evento = self.reserva_en(reserva, EstadoReserva::Preparando)?.evento;
        self.evento_mut(evento)?.liberar(ReservaId(reserva))?;
        let r = self.reserva_en(reserva, EstadoReserva::Preparando)?;
        r.estado = EstadoReserva::Cancelada(MotivoLiberacion::Rechazado);
        r.falta_terminar = true;
        Ok(())
    }

    /// Anota que la compra terminó. Una venta confirmada pasa a `Terminada`; una compra
    /// abortada sigue cancelada, y lo único que cambia es que ya no queda nada por hacer.
    fn terminar(&mut self, reserva: u64) -> Result<(), ErrorAplicar> {
        let r = self
            .reservas
            .get_mut(&reserva)
            .ok_or(ErrorAplicar::ReservaInexistente(reserva))?;
        if !r.falta_terminar {
            return Err(ErrorAplicar::EstadoInvalido {
                reserva,
                estado: r.estado,
            });
        }
        r.falta_terminar = false;
        if r.estado == EstadoReserva::Confirmada {
            r.estado = EstadoReserva::Terminada;
        }
        Ok(())
    }

    /// Marca una entrada como usada por ese pedido. Falla si no existe o si ya se usó.
    fn validar(&mut self, id_pedido: &str, entrada: EntradaId) -> Result<(), ErrorAplicar> {
        if !self.entrada_existe(&entrada) {
            return Err(ErrorAplicar::EntradaInexistente(entrada));
        }
        if self.usadas.contains_key(&entrada) {
            return Err(ErrorAplicar::EntradaYaUsada(entrada));
        }
        self.usadas.insert(entrada, id_pedido.to_string());
        if let Some(r) = self.reservas.get(&entrada.reserva) {
            *self.ingresados.entry(r.evento).or_default() += 1;
        }
        Ok(())
    }

    /// Devuelve a libres los asientos de una reserva que no se empezó a comprar.
    fn liberar(&mut self, reserva: u64, motivo: MotivoLiberacion) -> Result<(), ErrorAplicar> {
        let evento = self.reserva_en(reserva, EstadoReserva::Reservada)?.evento;
        self.evento_mut(evento)?.liberar(ReservaId(reserva))?;
        self.reserva_en(reserva, EstadoReserva::Reservada)?.estado =
            EstadoReserva::Cancelada(motivo);
        Ok(())
    }

    /// La reserva, si existe y está en el estado esperado.
    fn reserva_en(
        &mut self,
        reserva: u64,
        esperado: EstadoReserva,
    ) -> Result<&mut Reserva, ErrorAplicar> {
        let r = self
            .reservas
            .get_mut(&reserva)
            .ok_or(ErrorAplicar::ReservaInexistente(reserva))?;
        if r.estado != esperado {
            return Err(ErrorAplicar::EstadoInvalido {
                reserva,
                estado: r.estado,
            });
        }
        Ok(r)
    }

    /// El evento, mutable, o error si no está en el catálogo.
    fn evento_mut(&mut self, id: u32) -> Result<&mut Evento, ErrorAplicar> {
        self.eventos
            .get_mut(&id)
            .ok_or(ErrorAplicar::EventoInexistente(id))
    }
}
