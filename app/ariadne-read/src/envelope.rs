//! 用证书加密的 PDF 和邮件：密钥装在几个信封（PKCS #7）里，各给一张证书，只有带着私钥的人拆得开。
//!
//! 交给 Windows 去拆：证书和私钥都在它的证书存储里，私钥不经过这里。

use windows::Win32::Security::Cryptography::{
    CERT_OPEN_STORE_FLAGS, CERT_QUERY_ENCODING_TYPE, CERT_STORE_OPEN_EXISTING_FLAG,
    CERT_STORE_PROV_SYSTEM_W, CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_CURRENT_USER_ID,
    CERT_SYSTEM_STORE_LOCAL_MACHINE_ID, CERT_SYSTEM_STORE_LOCATION_SHIFT,
    CRYPT_DECRYPT_MESSAGE_PARA, CRYPT_MESSAGE_SILENT_KEYSET_FLAG, CertCloseStore, CertOpenStore,
    CryptDecryptMessage, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows::core::w;

/// PDF 的信封里只有一个密钥和几个字节的权限。
const LEAST: usize = 4096;
/// 一份文件里最多试这么多个信封。
const TRIES: usize = 10_000;

/// 一个证书存储，用完关上。
struct Store(HCERTSTORE);

impl Drop for Store {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: 是自己打开的，只关这一次。
        let _ = unsafe { CertCloseStore(Some(self.0), 0) };
    }
}

/// 拆开第一个拆得开的信封；没有对应的证书，或者用私钥之前要人确认时返回 `None`。
pub fn open(envelopes: &[&[u8]]) -> Option<Vec<u8>> {
    // PKCS #7 是一个 ASN.1 的 SEQUENCE，再短也有几十个字节。
    let mut real = (envelopes.iter())
        .filter(|e| e.len() > 32 && e[0] == 0x30)
        .take(TRIES)
        .peekable();
    real.peek()?;
    let places = [
        CERT_SYSTEM_STORE_CURRENT_USER_ID,
        CERT_SYSTEM_STORE_LOCAL_MACHINE_ID,
    ];
    let own = places.into_iter().filter_map(personal);
    #[cfg(test)]
    let own = own.chain(tests::store());
    let own: Vec<Store> = own.collect();
    real.find_map(|e| own.iter().find_map(|s| unseal(s, e)))
}

/// “个人”证书存储，只读。
#[allow(unsafe_code)]
fn personal(place: u32) -> Option<Store> {
    let flags = place << CERT_SYSTEM_STORE_LOCATION_SHIFT
        | CERT_STORE_READONLY_FLAG.0
        | CERT_STORE_OPEN_EXISTING_FLAG.0;
    // SAFETY: 名字是以零结尾的常量，调用期间一直有效。
    let store = unsafe {
        CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            CERT_QUERY_ENCODING_TYPE::default(),
            None,
            CERT_OPEN_STORE_FLAGS(flags),
            Some(w!("MY").as_ptr().cast()),
        )
    };
    store.ok().map(Store)
}

/// 系统的头文件里最后还有一项 `dwFlags`，绑定里没有写。
#[repr(C)]
struct Para {
    main: CRYPT_DECRYPT_MESSAGE_PARA,
    flags: u32,
}

/// 用 `store` 里的证书拆。不弹出任何窗口：文件可能只是在后台预先打开。
#[allow(unsafe_code)]
fn unseal(store: &Store, envelope: &[u8]) -> Option<Vec<u8>> {
    let stores = [store.0];
    let para = Para {
        main: CRYPT_DECRYPT_MESSAGE_PARA {
            cbSize: size_of::<Para>() as u32,
            dwMsgAndCertEncodingType: X509_ASN_ENCODING.0 | PKCS_7_ASN_ENCODING.0,
            cCertStore: 1,
            rghCertStore: stores.as_ptr().cast_mut(),
        },
        flags: CRYPT_MESSAGE_SILENT_KEYSET_FLAG,
    };
    // 拆开以后不会比信封大。
    let mut out = vec![0_u8; envelope.len().max(LEAST)];
    let mut long = u32::try_from(out.len()).ok()?;
    // SAFETY: 参数和其中的数组在调用期间都在，`cbSize` 说明了多出来的一项；`long` 就是 `out`
    // 的长度，写不过头。
    let done = unsafe {
        CryptDecryptMessage(
            &para.main,
            envelope,
            Some(out.as_mut_ptr()),
            Some(&mut long),
            None,
        )
    };
    done.ok()?;
    out.truncate(long as usize);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use specular_core::Source;
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPT_KEY_FLAGS, PFXImportCertStore, PKCS12_ALWAYS_CNG_KSP,
        PKCS12_NO_PERSIST_KEY,
    };

    /// 测试用的证书，只在内存里打开，不装进 Windows。
    pub(super) fn store() -> Option<Store> {
        import(include_bytes!("../tests/data/envelope.bin"), w!("test"))
    }

    #[allow(unsafe_code)]
    fn import(pfx: &[u8], password: windows::core::PCWSTR) -> Option<Store> {
        let blob = CRYPT_INTEGER_BLOB {
            cbData: pfx.len() as u32,
            pbData: pfx.as_ptr().cast_mut(),
        };
        let flags = CRYPT_KEY_FLAGS(PKCS12_NO_PERSIST_KEY.0 | PKCS12_ALWAYS_CNG_KSP.0);
        // SAFETY: 数据和密码在调用期间都在；私钥只在内存里，不写进系统。
        let store = unsafe { PFXImportCertStore(&blob, password, flags) };
        store.ok().map(Store)
    }

    /// 三种写法都拆得开；第一个信封不是给这张证书的。
    #[test]
    fn a_pdf_for_a_certificate_opens() {
        crate::install();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        for n in [2, 4, 5] {
            let path = dir.join(format!("envelope-{n}.pdf"));
            let source = Arc::new(Source::open(&path).unwrap());
            let s = crate::open(source).unwrap();
            let page = s.page_text(&specular_core::CancelToken::new());
            let text: String = page.unwrap().unwrap().chars.iter().collect();
            assert_eq!(text.trim(), "certificate", "{n}");
        }
    }
}
