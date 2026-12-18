//!Identificador de una reserva de asientos

///Numero unico de una reserva, la vincula con los asientos que retiene
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ReservaId(pub u64);
