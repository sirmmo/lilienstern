//! Signatures: ES256 over an entry's sender fields (SPEC §10.4, for entries made offline), and
//! the OIDC bearer tokens (JWTs) of AOTM's identity provider, Zitadel: RS256 or ES256, with the
//! keys of the issuer's JWKS.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use p256::ecdsa::signature::Verifier as _;
use rsa::pkcs1v15;
use rsa::{BigUint, RsaPublicKey};
use serde_json::Value;
use sha2::Sha256;

use crate::canonical::canonical;

/// An entry's signed part: its canonical JSON without seq, prev, auth, hash and sig.
pub fn signed_part(entry: &Value) -> String {
    let mut m = entry.as_object().cloned().unwrap_or_default();
    for k in ["seq", "prev", "auth", "hash", "sig"] {
        m.remove(k);
    }
    canonical(&Value::Object(m))
}

/// Checks `entry.sig` (ES256, IEEE P1363 r||s, base64) against a raw P-256 public key (base64).
pub fn verify_entry(entry: &Value, ecdsa_b64: &str) -> bool {
    if entry["sig"]["alg"] != "ES256" {
        return false;
    }
    let (Ok(key), Ok(sig)) = (
        STANDARD.decode(ecdsa_b64),
        STANDARD.decode(entry["sig"]["value"].as_str().unwrap_or("")),
    ) else {
        return false;
    };
    let (Ok(vk), Ok(sig)) = (
        p256::ecdsa::VerifyingKey::from_sec1_bytes(&key),
        p256::ecdsa::Signature::from_slice(&sig),
    ) else {
        return false;
    };
    vk.verify(signed_part(entry).as_bytes(), &sig).is_ok()
}

enum Key {
    Rsa(pkcs1v15::VerifyingKey<Sha256>),
    Ec(p256::ecdsa::VerifyingKey),
}

/// An issuer's signing keys, from its JWKS document.
#[derive(Default)]
pub struct Jwks {
    keys: Vec<(String, Key)>,
}

impl Jwks {
    /// Reads a JWKS (`{keys: [...]}`); keys of other kinds are skipped.
    pub fn parse(text: &str) -> Result<Jwks, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("JWKS: {e}"))?;
        let mut keys = vec![];
        for k in v["keys"].as_array().ok_or("JWKS without keys")? {
            let kid = k["kid"].as_str().unwrap_or("").to_string();
            let b =
                |f: &str| URL_SAFE_NO_PAD.decode(k[f].as_str().unwrap_or("").trim_end_matches('='));
            match k["kty"].as_str() {
                Some("RSA") => {
                    if let (Ok(n), Ok(e)) = (b("n"), b("e")) {
                        if let Ok(pk) = RsaPublicKey::new(
                            BigUint::from_bytes_be(&n),
                            BigUint::from_bytes_be(&e),
                        ) {
                            keys.push((kid, Key::Rsa(pkcs1v15::VerifyingKey::new(pk))));
                        }
                    }
                }
                Some("EC") if k["crv"] == "P-256" => {
                    if let (Ok(x), Ok(y)) = (b("x"), b("y")) {
                        let mut pt = vec![4u8];
                        pt.extend(x);
                        pt.extend(y);
                        if let Ok(vk) = p256::ecdsa::VerifyingKey::from_sec1_bytes(&pt) {
                            keys.push((kid, Key::Ec(vk)));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(Jwks { keys })
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// What a token must say.
#[derive(Clone, Debug, Default)]
pub struct TokenRules {
    pub issuer: String,
    /// Accepted audiences; empty: not checked (as AOTM does when OIDC_AUDIENCES is empty).
    pub audiences: Vec<String>,
    /// Test stacks only: unsigned tokens (`alg: none`) are taken at their word.
    pub unsigned: bool,
}

#[derive(Debug, PartialEq)]
pub enum TokenError {
    /// Signed by a key the JWKS does not have (fetch it again).
    UnknownKey(String),
    Bad(String),
}

const LEEWAY: u64 = 30;

/// Verifies a bearer token and returns the user it names: `preferred_username`, else `email`,
/// else `sub` (what AOTM calls the user, `Agent.owner`).
pub fn verify_token(
    token: &str,
    jwks: &Jwks,
    rules: &TokenRules,
    now_secs: u64,
) -> Result<String, TokenError> {
    let bad = |w: &str| TokenError::Bad(w.to_string());
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err(bad("not a JWT"));
    }
    let dec = |s: &str| {
        URL_SAFE_NO_PAD
            .decode(s.trim_end_matches('='))
            .map_err(|_| bad("not base64url"))
    };
    let header: Value = serde_json::from_slice(&dec(parts[0])?).map_err(|_| bad("a bad header"))?;
    let claims: Value = serde_json::from_slice(&dec(parts[1])?).map_err(|_| bad("bad claims"))?;
    let alg = header["alg"].as_str().unwrap_or("");
    let signed = format!("{}.{}", parts[0], parts[1]);
    if alg == "none" {
        if !rules.unsigned || !parts[2].is_empty() {
            return Err(bad("unsigned tokens are not accepted"));
        }
    } else {
        let sig = dec(parts[2])?;
        let kid = header["kid"].as_str().unwrap_or("");
        let candidates: Vec<&Key> = jwks
            .keys
            .iter()
            .filter(|(k, _)| kid.is_empty() || k == kid)
            .map(|(_, k)| k)
            .collect();
        if candidates.is_empty() {
            return Err(TokenError::UnknownKey(kid.to_string()));
        }
        let ok = candidates.iter().any(|k| match (alg, k) {
            ("RS256", Key::Rsa(vk)) => pkcs1v15::Signature::try_from(sig.as_slice())
                .is_ok_and(|s| vk.verify(signed.as_bytes(), &s).is_ok()),
            ("ES256", Key::Ec(vk)) => p256::ecdsa::Signature::from_slice(&sig)
                .is_ok_and(|s| vk.verify(signed.as_bytes(), &s).is_ok()),
            _ => false,
        });
        if !ok {
            return Err(bad("the signature does not verify"));
        }
        if claims["iss"].as_str() != Some(rules.issuer.as_str()) {
            return Err(bad("another issuer"));
        }
        if !rules.audiences.is_empty() {
            let aud: Vec<&str> = match &claims["aud"] {
                Value::String(a) => vec![a.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => vec![],
            };
            if !aud.iter().any(|a| rules.audiences.iter().any(|x| x == a)) {
                return Err(bad("another audience"));
            }
        }
        if claims["sub"].as_str().unwrap_or("").is_empty() {
            return Err(bad("no subject"));
        }
        if !claims["exp"].is_number() {
            return Err(bad("no expiry"));
        }
    }
    if let Some(exp) = claims["exp"].as_f64() {
        if (now_secs as f64) > exp + LEEWAY as f64 {
            return Err(bad("expired"));
        }
    }
    if let Some(nbf) = claims["nbf"].as_f64() {
        if (now_secs + LEEWAY) as f64 <= nbf {
            return Err(bad("not yet valid"));
        }
    }
    let user = ["preferred_username", "email", "sub"]
        .iter()
        .find_map(|k| claims[*k].as_str().filter(|s| !s.is_empty()))
        .ok_or_else(|| bad("no user"))?;
    if user.chars().count() > 200 || user.chars().any(char::is_control) {
        return Err(bad("an odd user name"));
    }
    Ok(user.to_string())
}

/// A token's `alg`, unverified (to know whether keys are needed at all).
pub fn alg_of(token: &str) -> Option<String> {
    let h = URL_SAFE_NO_PAD
        .decode(token.split('.').next()?.trim_end_matches('='))
        .ok()?;
    serde_json::from_slice::<Value>(&h).ok()?["alg"]
        .as_str()
        .map(str::to_string)
}

/// An unsigned token for `user` (tests and dev stacks, where `TokenRules::unsigned` is on).
pub fn unsigned_token(user: &str, exp: u64) -> String {
    let h = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let c = URL_SAFE_NO_PAD.encode(
        serde_json::json!({ "sub": format!("dev:{user}"), "preferred_username": user, "exp": exp })
            .to_string(),
    );
    format!("{h}.{c}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::SigningKey;

    use serde_json::json;

    fn es256_setup() -> (SigningKey, Jwks) {
        let sk = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let pt = sk.verifying_key().to_encoded_point(false);
        let jwks = json!({ "keys": [{ "kty": "EC", "crv": "P-256", "kid": "k1",
            "x": URL_SAFE_NO_PAD.encode(pt.x().unwrap()), "y": URL_SAFE_NO_PAD.encode(pt.y().unwrap()) }] });
        (sk, Jwks::parse(&jwks.to_string()).unwrap())
    }

    fn jwt(sk: &SigningKey, kid: &str, claims: Value) -> String {
        let h = URL_SAFE_NO_PAD.encode(json!({ "alg": "ES256", "kid": kid }).to_string());
        let c = URL_SAFE_NO_PAD.encode(claims.to_string());
        let s: p256::ecdsa::Signature = sk.sign(format!("{h}.{c}").as_bytes());
        format!("{h}.{c}.{}", URL_SAFE_NO_PAD.encode(s.to_bytes()))
    }

    #[test]
    fn tokens() {
        let (sk, jwks) = es256_setup();
        let rules = TokenRules {
            issuer: "https://auth.example".into(),
            audiences: vec!["app".into()],
            unsigned: false,
        };
        let good = json!({ "iss": "https://auth.example", "aud": ["app", "x"], "sub": "123", "preferred_username": "mira", "exp": 2000 });
        assert_eq!(
            verify_token(&jwt(&sk, "k1", good.clone()), &jwks, &rules, 1000),
            Ok("mira".into())
        );
        assert!(matches!(
            verify_token(&jwt(&sk, "k2", good.clone()), &jwks, &rules, 1000),
            Err(TokenError::UnknownKey(_))
        ));
        assert!(
            verify_token(&jwt(&sk, "k1", good.clone()), &jwks, &rules, 2100).is_err(),
            "expired"
        );
        let mut other = good.clone();
        other["aud"] = json!("y");
        assert!(
            verify_token(&jwt(&sk, "k1", other), &jwks, &rules, 1000).is_err(),
            "audience"
        );
        let mut other = good.clone();
        other["iss"] = json!("https://evil.example");
        assert!(
            verify_token(&jwt(&sk, "k1", other), &jwks, &rules, 1000).is_err(),
            "issuer"
        );
        let t = jwt(&sk, "k1", good);
        let forged = format!(
            "{}.{}",
            &t[..t.rfind('.').unwrap()],
            URL_SAFE_NO_PAD.encode([0u8; 64])
        );
        assert!(
            verify_token(&forged, &jwks, &rules, 1000).is_err(),
            "forged"
        );
        // Unsigned tokens: never, unless the dev switch is on.
        let u = unsigned_token("ana", 2000);
        assert!(verify_token(&u, &jwks, &rules, 1000).is_err());
        let dev = TokenRules {
            unsigned: true,
            ..rules
        };
        assert_eq!(verify_token(&u, &jwks, &dev, 1000), Ok("ana".into()));
        assert!(!TokenRules::default().unsigned);
    }

    #[test]
    fn entry_signatures() {
        let sk = SigningKey::from_slice(&[9u8; 32]).unwrap();
        let raw = STANDARD.encode(sk.verifying_key().to_encoded_point(false).as_bytes());
        let mut e = json!({ "v": "tabula/0.1", "id": "x", "body": { "n": 1.5 } });
        let s: p256::ecdsa::Signature = sk.sign(signed_part(&e).as_bytes());
        e["sig"] = json!({ "alg": "ES256", "kid": "k", "value": STANDARD.encode(s.to_bytes()) });
        assert!(verify_entry(&e, &raw));
        e["body"]["n"] = json!(2);
        assert!(!verify_entry(&e, &raw));
    }
}
