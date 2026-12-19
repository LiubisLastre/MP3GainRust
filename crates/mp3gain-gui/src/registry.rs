//! Lector en solo lectura del registro de Windows para el asistente de
//! importación de ajustes de la GUI clásica.
//!
//! La dependencia de `winreg` es exclusiva de Windows y el código solo abre la
//! clave con permisos de lectura (`KEY_READ`); nunca crea ni modifica valores
//! del registro. En el resto de plataformas la lectura devuelve un error y la
//! GUI no ofrece la acción.

use mp3gain_engine::RegistrySnapshot;

/// Lee la clave de ajustes de la GUI clásica en modo solo lectura.
///
/// # Errors
/// Devuelve un mensaje legible si la clave no existe, no se puede leer o la
/// plataforma no es Windows.
pub fn read_legacy_registry() -> Result<RegistrySnapshot, String> {
    platform::read()
}

#[cfg(windows)]
mod platform {
    use std::collections::BTreeMap;

    use mp3gain_engine::{LEGACY_REGISTRY_SUBKEY, RegistrySnapshot};
    use winreg::RegKey;
    use winreg::enums::{
        HKEY_CURRENT_USER, KEY_READ, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_QWORD, REG_SZ,
    };
    use winreg::types::FromRegValue;

    pub(super) fn read() -> Result<RegistrySnapshot, String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(LEGACY_REGISTRY_SUBKEY, KEY_READ)
            .map_err(|error| error.to_string())?;
        let mut values = BTreeMap::new();
        for item in key.enum_values() {
            let (name, value) = item.map_err(|error| error.to_string())?;
            values.insert(name, reg_value_to_string(&value));
        }
        Ok(RegistrySnapshot::new(values))
    }

    fn reg_value_to_string(value: &winreg::RegValue) -> String {
        match value.vtype {
            REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ => {
                String::from_reg_value(value).unwrap_or_default()
            }
            REG_DWORD => {
                u32::from_reg_value(value).map_or_else(|_| String::new(), |v| v.to_string())
            }
            REG_QWORD => {
                u64::from_reg_value(value).map_or_else(|_| String::new(), |v| v.to_string())
            }
            _ => value
                .bytes
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect(),
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use mp3gain_engine::RegistrySnapshot;

    pub(super) fn read() -> Result<RegistrySnapshot, String> {
        Err("the Windows registry is not available on this platform".to_string())
    }
}
