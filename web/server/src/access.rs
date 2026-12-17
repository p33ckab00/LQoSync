//! Cloudflare Access. Each request must have a valid token of the Access app.
//! Traefik also listens on the LAN and ZeroTier, so a login only at Cloudflare is not sufficient.
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Cloudflare puts the token of each request that passed Access in this header.
pub const HEADER: &str = "cf-access-jwt-assertion";

#[derive(Clone)]
pub struct Access {
    keys: Arc<RwLock<HashMap<String, DecodingKey>>>,
    check: Arc<Validation>,
}

/// The team domain without `https://` and `/`, for example `team.cloudflareaccess.com`.
pub fn team(s: &str) -> &str {
    s.trim()
        .trim_start_matches("https://")
        .trim_end_matches('/')
}

impl Access {
    pub fn new(team: &str, aud: &str) -> Self {
        // Only RS256: a token with an other algorithm (`none`, HS256) is refused.
        let mut check = Validation::new(Algorithm::RS256);
        check.set_audience(&[aud.trim()]);
        check.set_issuer(&[format!("https://{team}")]);
        check.set_required_spec_claims(&["exp", "iss", "aud"]);
        check.validate_nbf = true;
        Access {
            keys: Arc::default(),
            check: Arc::new(check),
        }
    }

    /// Use the keys of this set. An empty or bad set keeps the keys from before.
    pub fn set_keys(&self, set: &JwkSet) -> usize {
        let keys: HashMap<String, DecodingKey> = set
            .keys
            .iter()
            .filter_map(|k| Some((k.common.key_id.clone()?, DecodingKey::from_jwk(k).ok()?)))
            .collect();
        let n = keys.len();
        if n > 0 {
            *self.keys.write().unwrap_or_else(|e| e.into_inner()) = keys;
        }
        n
    }

    pub fn allows(&self, token: &str) -> bool {
        let Some(kid) = decode_header(token).ok().and_then(|h| h.kid) else {
            return false;
        };
        let keys = self.keys.read().unwrap_or_else(|e| e.into_inner());
        keys.get(&kid)
            .is_some_and(|k| decode::<serde::de::IgnoredAny>(token, k, &self.check).is_ok())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde_json::json;

    // Made for the tests only. It is not a key of a real Access app.
    const KEY: &[u8] = include_bytes!("../testdata/access-test-key.rsa");
    const JWKS: &str = include_str!("../testdata/access-test-jwks.json");
    pub const TEAM: &str = "team.cloudflareaccess.com";
    pub const AUD: &str = "aud-tag";

    fn now() -> i64 {
        crate::now() as i64
    }

    pub fn access() -> Access {
        let a = Access::new(TEAM, AUD);
        assert_eq!(a.set_keys(&serde_json::from_str(JWKS).unwrap()), 1);
        a
    }

    pub fn token_with(kid: &str, claims: serde_json::Value) -> String {
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some(kid.into());
        encode(&h, &claims, &EncodingKey::from_rsa_pem(KEY).unwrap()).unwrap()
    }

    pub fn token() -> String {
        let iss = format!("https://{TEAM}");
        token_with(
            "test-kid",
            json!({"iss": iss, "aud": [AUD], "exp": now() + 600, "nbf": now() - 10}),
        )
    }

    #[test]
    fn allows_a_good_token_only() {
        let a = access();
        assert!(a.allows(&token()));
        let iss = format!("https://{TEAM}");
        let exp = now() + 600;
        for (why, claims) in [
            (
                "other app",
                json!({"iss": iss, "aud": ["other"], "exp": exp}),
            ),
            (
                "other team",
                json!({"iss": "https://evil.cloudflareaccess.com", "aud": [AUD], "exp": exp}),
            ),
            (
                "expired",
                json!({"iss": iss, "aud": [AUD], "exp": now() - 120}),
            ),
            (
                "not yet",
                json!({"iss": iss, "aud": [AUD], "exp": exp, "nbf": now() + 600}),
            ),
            ("no exp", json!({"iss": iss, "aud": [AUD]})),
        ] {
            assert!(!a.allows(&token_with("test-kid", claims)), "{why}");
        }
        let good = json!({"iss": iss, "aud": [AUD], "exp": exp});
        assert!(
            !a.allows(&token_with("other-kid", good.clone())),
            "unknown key"
        );
        assert!(!a.allows(""), "empty");
        assert!(!a.allows("a.b.c"), "garbage");
    }

    #[test]
    fn refuses_a_token_without_an_rsa_signature() {
        let a = access();
        let iss = format!("https://{TEAM}");
        let claims = json!({"iss": iss, "aud": [AUD], "exp": now() + 600});
        let mut h = Header::new(Algorithm::HS256);
        h.kid = Some("test-kid".into());
        let hs = encode(&h, &claims, &EncodingKey::from_secret(JWKS.as_bytes())).unwrap();
        assert!(!a.allows(&hs));
        // The good token without its signature.
        let t = token();
        let bare = format!("{}.", t.rsplit_once('.').unwrap().0);
        assert!(!a.allows(&bare));
    }

    #[test]
    fn a_bad_key_set_keeps_the_keys() {
        let a = access();
        assert_eq!(a.set_keys(&JwkSet { keys: vec![] }), 0);
        assert!(a.allows(&token()));
    }

    #[test]
    fn team_takes_the_domain_from_a_url() {
        assert_eq!(
            team(" https://x.cloudflareaccess.com/ "),
            "x.cloudflareaccess.com"
        );
        assert_eq!(team("x.cloudflareaccess.com"), "x.cloudflareaccess.com");
    }
}
