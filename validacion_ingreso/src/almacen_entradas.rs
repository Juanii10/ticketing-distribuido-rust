//! Interfaz común de las estrategias de validación, para compararlas con la misma carga.

use crate::resultado_validacion::ResultadoValidacion;
use std::future;

/// Almacén de entradas que decide de forma atómica si una entrada puede ingresar.
pub trait AlmacenEntradas: Send + Sync {
    /// Marca la entrada como usada si existe y no estaba usada.
    /// Ante validaciones simultáneas de la misma entrada, solo una devuelve `Aceptada`.
    /// Puede bloquear el hilo que la llama hasta tener la respuesta, así que es para hilos
    /// comunes, como los de los tests y el benchmark.
    fn validar(&self, entrada_id: &str) -> ResultadoValidacion;

    /// Lo mismo que `validar`, para las tareas del servidor: espera la respuesta sin trabar el
    /// hilo del runtime. Con un candado se valida en el momento, porque la sección crítica es
    /// corta y no espera nada. El actor por puerta lo reemplaza, porque su respuesta llega por un
    /// canal. Con `Self: Sized` queda afuera de `dyn AlmacenEntradas`, que es como usan el
    /// almacén los tests y el benchmark.
    fn validar_desde_tarea(
        &self,
        entrada_id: &str,
    ) -> impl Future<Output = ResultadoValidacion> + Send
    where
        Self: Sized,
    {
        future::ready(self.validar(entrada_id))
    }
}
