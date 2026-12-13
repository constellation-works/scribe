//! Throwaway release-signing keypair and signer for update tests.

/// A throwaway 2048-bit RSA keypair for release-signing tests only. It
/// signs nothing real: the private half is here so tests can sign a fake
/// checksum list exactly as the release workflow does.
pub(super) const TEST_SIGNING_PUB: &str = "-----BEGIN PUBLIC KEY-----
MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAo+RE7esE+MXoqxkFRYDx
39sNlXGjklqe3K7XoTTliOlidXsQqq5I5qKEAEGmX1yKgCJ1Xc05x7AQUji+hTYz
/ZOxj15OuD5+0PjKmbgcQ+K7UbScBAHLqL0DD/D2gMqjBNfeMy0U7yPqfc8pIX3v
mNCFYJyNK1agPVaxct+K/hBfGGs2m1QV9T1QzSWZvEO3ZdQJ8jIoS0WrwYbD59OI
Wz3jRjxb6HuTTuDE5f0dcn2iGM17N/NWjmrZsAROdzdZz4CwyUKnzbKqH5viFm7N
JezbIkJUPrzhBIx5p7r7d5t/gOUiLSgEeai3En4bpqTzq1+DbwyxjcIQ5Mu+qrmj
LQIDAQAB
-----END PUBLIC KEY-----
";

/// The private half of [`TEST_SIGNING_PUB`]. Test-only; never a release key.
pub(super) const TEST_SIGNING_KEY: &str = "-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCj5ETt6wT4xeir
GQVFgPHf2w2VcaOSWp7crtehNOWI6WJ1exCqrkjmooQAQaZfXIqAInVdzTnHsBBS
OL6FNjP9k7GPXk64Pn7Q+MqZuBxD4rtRtJwEAcuovQMP8PaAyqME194zLRTvI+p9
zykhfe+Y0IVgnI0rVqA9VrFy34r+EF8YazabVBX1PVDNJZm8Q7dl1AnyMihLRavB
hsPn04hbPeNGPFvoe5NO4MTl/R1yfaIYzXs381aOatmwBE53N1nPgLDJQqfNsqof
m+IWbs0l7NsiQlQ+vOEEjHmnuvt3m3+A5SItKAR5qLcSfhumpPOrX4NvDLGNwhDk
y76quaMtAgMBAAECggEAF72p5IMOcdENbreNpW9T2lcbhSH0jW9WIuaq8r28YFRa
gGUm2WqswcgZ8gWQibDYmU4kjUV80Lnm61ov8xESf/Gkn32MTrEy4qefhZv/cDAI
bYIJtaTi8RsMNgN0WdzAt6Njmys1JJ0hyz62mRTqn8rY/1E+O+BtDuWfh+Hs+vd9
ccwGKbpASM/9jyK9/y1GGTcKmsj2SbaoXIoY3WTQopeI1Ff7Idg16q0swbr0c1xF
yn8cWtpfTKH1MhwmX3OGd4Vzu3RGQBu5C9I++H6M1j8s7SbS9MPbtWnm9DIrvGbQ
iG8rHJlTv7VJih2+H3nltfqFm0G+s4GUH4ZshpQpiwKBgQDk0TEEbcQA7exPKVYY
fuzMuuT7txl87SiQEwZy8+tWqgNFfsW75+HPUtv/R9wt31dN2QT+aN4833KGae78
dWngs5AM4DijnT0wLjc02KpEtPcy4+LwpOulN7bTgBWhzX312OiLMOj4ufKGUQNv
q6QZUtrXEy58gobnWdKNC4yPOwKBgQC3XI7iHBPq7ueq+1jTH52q5NNd1q/1i73I
LTpsZAaqKiOd2ZADlA3RxFvVOFBBh2ZsOl2czgnB0LKD8fsmhZ1CqfUp5+7v6gZf
fQA8Ep8wmwakGHcknqmmAtuLbdkZeG3zmSL1/gAt34fGjbJ8DmsNgNbgU/UhGItv
n82hEknAtwKBgQC5bspxk17vfeEu+gnayimvdJqTX3xZYHyp3bExQXlr/1WtYSJv
uGioMrc095B44HGJFiHU5zmLTW4rfff+Qkzum7ZWqPNdrNTkkd+NhTTff2SBqmrE
qHKLr04LstZVDQpSTVmPS7DRuSfRMCA/xHK1Tw8ok1Pt9X3MSV+3jC959wKBgBPm
ptdhpsPD5D8Jgq1/a/RlW49+wqBK53E3f3TOMm77ndv/BgNtaUaQIkt1Djjegj5S
42AmeKahiQ6LD/AxZk0a9zHyK1u8sa5hecoLV13GJaVfxmaiFdWfz8ZFSN/b00sy
HrpGNCzGaw0gyfNu+S2BA1Fbq2pJKLEXzhCiVIDnAoGAeQNW9+RItuqOVrTle8iT
WvR1DZoLkGnzDMn8x/dblpfpMdHRUTpQk/EJ3etgNJWmiRiwx3PwOBtQHFwpYGTK
KnxzG5WRztYfX0kbvbw6+CaGXCDWpzv46JQTY+xYZdC9MWd3D7GMuTbHaJPGSbuP
XL8QkDg4zwr0WBqXj98rqAc=
-----END PRIVATE KEY-----
";

/// Sign `manifest` with the throwaway test key, as the release workflow
/// signs `scribe-checksums.txt` (RSA PKCS#1 v1.5 over SHA-256).
pub(super) fn sign_checksums(manifest: &[u8]) -> Vec<u8> {
    use rsa::pkcs1v15::SigningKey;
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::signature::{SignatureEncoding, Signer};
    use sha2::Sha256;

    let private_key =
        rsa::PrivateKey::from_pkcs8_pem(TEST_SIGNING_KEY).unwrap_or_else(|error| panic!("{error}"));
    SigningKey::<Sha256>::new(private_key)
        .sign(manifest)
        .to_vec()
}
