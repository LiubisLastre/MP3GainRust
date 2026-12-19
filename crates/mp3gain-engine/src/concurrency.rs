//! Política de concurrencia para el análisis en paralelo.
//!
//! El máximo recomendado se calcula a partir de los procesadores lógicos
//! disponibles para el proceso: el 75 % redondeado hacia abajo, con un mínimo
//! de 1. El tope duro lo aplica cada interfaz (por ejemplo, la GUI limita el
//! campo al número de procesadores detectados).

/// Número de procesadores lógicos disponibles para el proceso.
///
/// Usa `std::thread::available_parallelism()` y devuelve al menos 1 aunque la
/// plataforma no pueda determinar el valor.
#[must_use]
pub fn logical_processors() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// Número máximo recomendado de trabajos de análisis para un equipo con
/// `logical_processors` procesadores lógicos.
///
/// Es el 75 % redondeado hacia abajo, con un mínimo de 1. Con un único
/// procesador lógico el resultado es 1 (100 %), que es inevitable.
#[must_use]
pub fn recommended_jobs_for(logical_processors: usize) -> usize {
    (logical_processors.saturating_mul(3) / 4).max(1)
}

/// Número máximo recomendado de trabajos de análisis para este equipo.
#[must_use]
pub fn recommended_jobs() -> usize {
    recommended_jobs_for(logical_processors())
}

/// Número de trabajos de análisis usado por defecto.
///
/// Coincide con el máximo recomendado: el 75 % de los procesadores lógicos
/// disponibles, redondeado hacia abajo y con mínimo 1.
#[must_use]
pub fn default_jobs() -> usize {
    recommended_jobs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommended_jobs_rounds_down_to_75_percent() {
        let cases = [
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 2),
            (4, 3),
            (5, 3),
            (6, 4),
            (7, 5),
            (8, 6),
            (12, 9),
            (16, 12),
            (20, 15),
            (32, 24),
            (64, 48),
            (128, 96),
        ];
        for (threads, expected) in cases {
            assert_eq!(recommended_jobs_for(threads), expected, "N={threads}");
        }
    }

    #[test]
    fn detected_policy_is_consistent() {
        let detected = logical_processors();
        assert!(detected >= 1);
        assert_eq!(default_jobs(), recommended_jobs());
        assert_eq!(recommended_jobs(), recommended_jobs_for(detected));
        assert!(default_jobs() <= detected);
    }
}
