//! macOS 原生钥匙串（Keychain）安全存储实现，满足 `cccc_client_core::SecureStore`。
//!
//! 仅存放每个已配对远端 Host 的 Ed25519 设备私钥；严禁将私钥明文写入普通文件、日志或错误消息。

use cccc_client_core::{SecureStore, SecureStoreError};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

const KEYCHAIN_SERVICE: &str = "ai.dweb.4c.mac.device-key";
/// Apple Security.framework `errSecItemNotFound`。
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

/// 基于 macOS Keychain Services 的 `SecureStore`。
#[derive(Clone, Copy, Debug, Default)]
pub struct MacKeychainStore;

impl SecureStore for MacKeychainStore {
    fn load(&self, name: String) -> Result<Option<Vec<u8>>, SecureStoreError> {
        match get_generic_password(KEYCHAIN_SERVICE, &name) {
            Ok(secret) => Ok(Some(secret)),
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(err) => Err(SecureStoreError::Failed {
                detail: format!("读取钥匙串凭据失败 (code={})", err.code()),
            }),
        }
    }

    fn save(&self, name: String, secret: Vec<u8>) -> Result<(), SecureStoreError> {
        set_generic_password(KEYCHAIN_SERVICE, &name, &secret).map_err(|err| {
            SecureStoreError::Failed {
                detail: format!("保存钥匙串凭据失败 (code={})", err.code()),
            }
        })
    }

    fn delete(&self, name: String) -> Result<(), SecureStoreError> {
        match delete_generic_password(KEYCHAIN_SERVICE, &name) {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(err) => Err(SecureStoreError::Failed {
                detail: format!("删除钥匙串凭据失败 (code={})", err.code()),
            }),
        }
    }
}
