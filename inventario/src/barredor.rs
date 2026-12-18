//! Hilo que hace vencer las reservas cada cierto tiempo.
use crate::almacen_inventario::AlmacenInventario;
use crate::inventario_con_vencimiento::InventarioConVencimiento;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Hilo en segundo plano que llama a `vencer` cada cierto tiempo.
///
/// Es un hilo y no una tarea de Tokio porque lo que hace es trabajo de CPU: recorre los
/// vencimientos y libera asientos del inventario en memoria, bajo los `Mutex` de `std`, sin red
/// ni disco. Entre barrido y barrido no ocupa la CPU: duerme en `recv_timeout`. Además el
/// inventario es una biblioteca sin runtime, que usan hilos comunes (los tests y
/// `benchmark_candados`). El nodo no lo usa: ahí las reservas vencidas las libera la tarea del
/// retomador, a través del log.
pub struct Barredor {
    /// Al soltar este extremo, el hilo se entera de que tiene que terminar.
    parar: Sender<()>,
    /// Hilo que hace los barridos.
    hilo: JoinHandle<()>,
}

impl Barredor {
    /// Arranca el hilo: cada `cada` libera las reservas vencidas del inventario.
    pub fn iniciar<A>(inventario: Arc<InventarioConVencimiento<A>>, cada: Duration) -> Self
    where
        A: AlmacenInventario + 'static,
    {
        let (parar, recibir) = mpsc::channel::<()>();
        let hilo = thread::spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = recibir.recv_timeout(cada) {
                inventario.vencer(Instant::now());
            }
        });
        Barredor { parar, hilo }
    }

    /// Avisa al hilo que termine y espera a que lo haga.
    pub fn detener(self) {
        drop(self.parar);
        self.hilo
            .join()
            .expect("el hilo barredor terminó en pánico");
    }
}
