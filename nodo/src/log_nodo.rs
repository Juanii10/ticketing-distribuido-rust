//! El log de un nodo en memoria: las entradas que anotó, hasta cuál está confirmado y el estado
//! de ventas al que se llega aplicando las confirmadas.
//!
//! Anotar y aplicar son dos pasos distintos. Una entrada se anota cuando llega y queda en el log
//! sin tocar el estado; se aplica recién cuando se confirma, es decir, cuando el líder sabe que
//! está en el disco de una mayoría. Como el estado solo cambia con lo confirmado, nunca hay nada
//! que deshacer en él.
//!
//! Una entrada se identifica por su secuencia y la época en que se creó: dos entradas con la
//! misma secuencia y la misma época son la misma. Con eso una réplica comprueba que su log es
//! igual al del líder antes de aceptar lo que le manda, y descarta lo que no coincide. Solo se
//! descartan entradas sin confirmar, así que descartar tampoco deshace nada en el estado.
//!
//! También guarda la época del nodo, la más alta que adoptó. Es una promesa: quien adoptó una
//! época no acepta a un líder de una anterior. Por eso queda en disco igual que las entradas.
//!
//! Acá no se escribe en disco: cada cambio devuelve la línea que hay que agregar al archivo, y
//! quien llama decide cuándo esperar al disco.

use crate::entrada_log::EntradaLog;
use crate::error_aplicar::ErrorAplicar;
use crate::estado_replicado::EstadoReplicado;
use crate::linea_log::LineaLog;
use crate::operacion::Operacion;
use crate::recepcion::Recepcion;

/// Log de un nodo y el estado que sale de aplicar lo confirmado.
pub struct LogNodo {
    /// Entradas anotadas, en orden: la de secuencia `s` está en la posición `s - 1`.
    entradas: Vec<EntradaLog>,
    /// Última secuencia confirmada. Todas las entradas hasta ella están aplicadas, y ninguna
    /// posterior lo está.
    confirmado: u64,
    /// Estado de ventas al que se llega aplicando, en orden, las entradas confirmadas.
    replicado: EstadoReplicado,
    /// Época más alta que el nodo adoptó. Arranca en cero: ninguna elección todavía.
    epoca: u64,
}

impl LogNodo {
    /// Log vacío sobre el estado inicial.
    pub fn nuevo(replicado: EstadoReplicado) -> Self {
        LogNodo {
            entradas: Vec::new(),
            confirmado: 0,
            replicado,
            epoca: 0,
        }
    }

    /// Reconstruye el log a partir de las líneas del archivo, en el orden en que se escribieron.
    /// Las entradas quedan anotadas y se aplican solo hasta el último registro de commit: lo que
    /// sigue está anotado pero todavía no se sabe si se confirmó. Una entrada con una secuencia
    /// que ya estaba reemplaza a esa y a las que le seguían: es lo que quedó escrito cuando el
    /// nodo descartó entradas sin confirmar para seguir a un líder. La época es la última que
    /// encuentra anotada, y nunca menor que la de una entrada. Un archivo que no se puede
    /// seguir (una entrada fuera de orden, un commit de algo que no está, una entrada confirmada
    /// que no se puede aplicar) es un error, y el nodo no arranca con él.
    pub fn recuperar(replicado: EstadoReplicado, lineas: &[LineaLog]) -> Result<LogNodo, String> {
        let mut log = LogNodo::nuevo(replicado);
        for linea in lineas {
            match linea {
                LineaLog::Entrada(entrada) => {
                    let (minima, maxima) = (log.confirmado + 1, log.ultima_seq() + 1);
                    if entrada.seq < minima || entrada.seq > maxima {
                        return Err(format!(
                            "la entrada {} está fuera de orden: se esperaba una entre la {minima} y la {maxima}",
                            entrada.seq
                        ));
                    }
                    log.epoca = log.epoca.max(entrada.epoca);
                    log.anotar(entrada.clone());
                }
                LineaLog::Epoca(epoca) => log.epoca = log.epoca.max(*epoca),
                LineaLog::Commit(seq) => {
                    if *seq > log.ultima_seq() {
                        return Err(format!(
                            "hay un commit de la seq {seq} y el log llega hasta la {}",
                            log.ultima_seq()
                        ));
                    }
                    log.confirmar_hasta(*seq).map_err(|error| {
                        format!(
                            "la seq {} está confirmada y no se puede aplicar: {error}",
                            log.confirmado + 1
                        )
                    })?;
                }
            }
        }
        Ok(log)
    }

    /// Secuencia de la última entrada anotada, confirmada o no. Cero si el log está vacío.
    pub fn ultima_seq(&self) -> u64 {
        self.entradas.len() as u64
    }

    /// Época del nodo: la más alta que adoptó.
    pub fn epoca(&self) -> u64 {
        self.epoca
    }

    /// Adopta una época mayor a la actual y devuelve la línea para el disco, que tiene que estar
    /// escrita antes de contestar el mensaje que la trajo. Con una época igual o menor no hace
    /// nada y devuelve `None`.
    pub fn adoptar_epoca(&mut self, epoca: u64) -> Option<LineaLog> {
        if epoca <= self.epoca {
            return None;
        }
        self.epoca = epoca;
        Some(LineaLog::Epoca(epoca))
    }

    /// Última secuencia confirmada, que es también la última aplicada.
    pub fn confirmado(&self) -> u64 {
        self.confirmado
    }

    /// Estado de ventas, con todo lo confirmado aplicado y nada más.
    pub fn replicado(&self) -> &EstadoReplicado {
        &self.replicado
    }

    /// La entrada anotada con esa secuencia, si está.
    pub fn entrada(&self, seq: u64) -> Option<&EntradaLog> {
        let posicion = usize::try_from(seq.checked_sub(1)?).ok()?;
        self.entradas.get(posicion)
    }

    /// Época en que se creó la entrada con esa secuencia, si está. La secuencia cero, que es el
    /// log vacío, cuenta como de la época cero: así el primer `REPLICAR` tiene con qué comparar.
    pub fn epoca_de(&self, seq: u64) -> Option<u64> {
        if seq == 0 {
            return Some(0);
        }
        self.entrada(seq).map(|entrada| entrada.epoca)
    }

    /// Entradas anotadas a partir de la secuencia `desde`, a lo sumo `maximo`.
    pub fn desde(&self, desde: u64, maximo: usize) -> &[EntradaLog] {
        let inicio = usize::try_from(desde.saturating_sub(1))
            .unwrap_or(usize::MAX)
            .min(self.entradas.len());
        let fin = inicio.saturating_add(maximo).min(self.entradas.len());
        &self.entradas[inicio..fin]
    }

    /// Pone la entrada en su secuencia. Si ahí o más adelante había otras, las descarta.
    fn anotar(&mut self, entrada: EntradaLog) {
        self.entradas
            .truncate(usize::try_from(entrada.seq.saturating_sub(1)).unwrap_or(usize::MAX));
        self.entradas.push(entrada);
    }

    /// Recibe lo que manda el líder en un `REPLICAR`: la secuencia y la época de la entrada
    /// anterior a las que trae, y las entradas, cada una con su época. Es lo que hace una
    /// réplica, igual para el latido, una escritura y la puesta al día.
    ///
    /// Primero controla la entrada anterior: si no la tiene, le falta; si la tiene con otra
    /// época, no coincide. Que la anterior coincida prueba que todo lo de antes también, porque
    /// cada entrada se aceptó con este mismo control. Después recorre las entradas: la que ya
    /// tiene igual la saltea; si en esa secuencia tenía otra, la descarta junto con todo lo que
    /// sigue; y anota la del líder. No aplica nada: eso lo hace `confirmar_hasta`.
    pub fn recibir(
        &mut self,
        seq_anterior: u64,
        epoca_anterior: u64,
        entradas: &[(u64, Operacion)],
    ) -> Recepcion {
        match self.epoca_de(seq_anterior) {
            None => return Recepcion::Falta(self.ultima_seq() + 1),
            Some(epoca) if epoca != epoca_anterior => {
                // una entrada confirmada es igual en todos los nodos: si no coincide, algo se
                // rompió antes y no se puede seguir
                return if seq_anterior <= self.confirmado {
                    Recepcion::Conflicto(seq_anterior)
                } else {
                    Recepcion::NoCoincide
                };
            }
            Some(_) => {}
        }
        let mut lineas = Vec::new();
        for (seq, (epoca, operacion)) in (seq_anterior + 1..).zip(entradas) {
            match self.epoca_de(seq) {
                Some(mia) if mia == *epoca => continue,
                Some(_) if seq <= self.confirmado => return Recepcion::Conflicto(seq),
                _ => {}
            }
            let entrada = EntradaLog {
                seq,
                epoca: *epoca,
                operacion: operacion.clone(),
            };
            self.anotar(entrada.clone());
            lineas.push(LineaLog::Entrada(entrada));
        }
        Recepcion::Aceptado {
            hasta: seq_anterior + entradas.len() as u64,
            lineas,
        }
    }

    /// Anota al final del log una entrada nueva, creada en la época `epoca`, y devuelve la línea
    /// para el disco. No la aplica. La usa el líder cuando decide una escritura.
    pub fn agregar(&mut self, epoca: u64, operacion: Operacion) -> LineaLog {
        let entrada = EntradaLog {
            seq: self.ultima_seq() + 1,
            epoca,
            operacion,
        };
        self.entradas.push(entrada.clone());
        LineaLog::Entrada(entrada)
    }

    /// Da por confirmado todo hasta `seq` y aplica, en orden, las entradas que faltaba aplicar.
    /// Nunca pasa de la última anotada. Devuelve el registro de commit para el disco, o `None` si
    /// no había nada nuevo que confirmar.
    ///
    /// Si una entrada no se puede aplicar devuelve el error y deja confirmado hasta la anterior.
    /// Eso no pasa si el protocolo se cumple, porque el líder decidió cada entrada sobre este
    /// mismo estado: quien llama tiene que detener el nodo.
    pub fn confirmar_hasta(&mut self, seq: u64) -> Result<Option<LineaLog>, ErrorAplicar> {
        let hasta = seq.min(self.ultima_seq());
        if hasta <= self.confirmado {
            return Ok(None);
        }
        for entrada in &self.entradas[self.confirmado as usize..hasta as usize] {
            self.replicado.aplicar(&entrada.operacion)?;
            self.confirmado = entrada.seq;
        }
        Ok(Some(LineaLog::Commit(hasta)))
    }
}
