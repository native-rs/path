use std::{mem::size_of, os::windows::ffi::OsStrExt, path::Path, ptr, slice};
use windows::{
    Win32::{
        Foundation::{HWND, INVALID_HANDLE_VALUE, TRUST_E_NO_SIGNER_CERT},
        Security::{
            Cryptography::{CRYPT_INTEGER_BLOB, CertCompareCertificateName, X509_ASN_ENCODING},
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
                WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
                WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
                WTHelperProvDataFromStateData, WinVerifyTrust,
            },
        },
        Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
        },
    },
    core::{PCWSTR, w},
};

pub(super) fn trusted_publisher(path: &Path) -> Result<Vec<u8>, u32> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            HWND(INVALID_HANDLE_VALUE.0),
            &mut policy,
            ptr::from_mut(&mut trust).cast(),
        )
    };
    let result = if status == 0 {
        // The provider owns these pointers until WTD_STATEACTION_CLOSE. Copy the subject first.
        let subject = unsafe {
            let provider = WTHelperProvDataFromStateData(trust.hWVTStateData);
            let signer = if provider.is_null() {
                ptr::null_mut()
            } else {
                WTHelperGetProvSignerFromChain(provider, 0, false, 0)
            };
            if signer.is_null() {
                None
            } else {
                WTHelperGetProvCertFromChain(signer, 0)
                    .as_ref()
                    .and_then(|cert| cert.pCert.as_ref())
                    .and_then(|cert| cert.pCertInfo.as_ref())
                    .map(|info| info.Subject)
                    .filter(|value| !value.pbData.is_null() && value.cbData > 2)
                    .map(|value| {
                        slice::from_raw_parts(value.pbData, value.cbData as usize).to_vec()
                    })
            }
        };
        subject.ok_or(TRUST_E_NO_SIGNER_CERT.0 as u32)
    } else {
        Err(status as u32)
    };
    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            HWND(INVALID_HANDLE_VALUE.0),
            &mut policy,
            ptr::from_mut(&mut trust).cast(),
        );
    }
    result
}

fn same_publisher(left: &[u8], right: &[u8]) -> bool {
    let name = |subject: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: subject.len() as u32,
        pbData: subject.as_ptr().cast_mut(),
    };
    // Both names were returned by the trusted Authenticode provider. The API reads them only.
    unsafe { CertCompareCertificateName(X509_ASN_ENCODING, &name(left), &name(right)).as_bool() }
}

pub(super) fn verify_setup(
    path: &Path,
    expected: [u32; 3],
    publisher: &[u8],
) -> Result<(), String> {
    if file_version(path) != Some(expected) {
        return Err("Версия установщика не совпадает с версией выпуска.".into());
    }
    let actual = trusted_publisher(path)
        .map_err(|code| format!("Windows не подтвердила подпись установщика (0x{code:08X})."))?;
    if !same_publisher(&actual, publisher) {
        return Err("Установщик подписан другим издателем.".into());
    }
    Ok(())
}

fn file_version(path: &Path) -> Option<[u32; 3]> {
    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let filename = PCWSTR(file.as_ptr());
    let size = unsafe { GetFileVersionInfoSizeW(filename, None) };
    if !(1..=1024 * 1024).contains(&size) {
        return None;
    }
    let mut bytes = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
    unsafe { GetFileVersionInfoW(filename, None, size, bytes.as_mut_ptr().cast()) }.ok()?;
    let mut fixed = ptr::null_mut();
    let mut length = 0u32;
    if !unsafe { VerQueryValueW(bytes.as_ptr().cast(), w!("\\"), &mut fixed, &mut length) }
        .as_bool()
        || length < size_of::<VS_FIXEDFILEINFO>() as u32
        || fixed.is_null()
    {
        return None;
    }
    // VerQueryValueW returns a pointer into bytes, which stays alive for the read.
    let fixed = unsafe { fixed.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    if fixed.dwSignature != 0xfeef_04bd {
        return None;
    }
    Some([
        fixed.dwFileVersionMS >> 16,
        fixed.dwFileVersionMS & 0xffff,
        fixed.dwFileVersionLS >> 16,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_the_pe_version_embedded_in_path_and_rejects_an_unsigned_binary() {
        let exe = std::env::current_exe().unwrap();
        let version = crate::update::numeric_version(env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(file_version(&exe), Some(version));
        assert!(
            verify_setup(&exe, [99, 99, 99], b"")
                .unwrap_err()
                .contains("Версия")
        );
        assert!(verify_setup(&exe, version, b"").is_err());
    }

    #[test]
    #[ignore = "requires PATH_SIGNED_TEST_BINARY and the current Windows trust store"]
    fn accepts_a_trusted_windows_signature_and_matches_its_publisher() {
        let path = std::env::var_os("PATH_SIGNED_TEST_BINARY").unwrap();
        let path = Path::new(&path);
        let publisher =
            trusted_publisher(path).unwrap_or_else(|code| panic!("WinVerifyTrust: 0x{code:08X}"));
        let version = file_version(path).expect("signed test binary has version information");
        verify_setup(path, version, &publisher).unwrap();
    }
}
