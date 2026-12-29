//! Authentification partagée : comparaison constante de jetons et de mots de
//! passe (Gshine et gremote).

/// Comparaison en temps constant de deux secrets (octets).
pub fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Extrait le jeton d'une requête WebSocket : paramètre `token`, en-tête
/// `Authorization: Bearer <jeton>` ou cookie `gshine_session`.
pub fn token_from_query(query: Option<&str>, authorization: Option<&str>, cookie: Option<&str>) -> Option<String> {
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("token=") {
                if !v.is_empty() {
                    return Some(percent_decode(v));
                }
            }
        }
    }
    if let Some(raw) = authorization {
        if let Some(tok) = raw.strip_prefix("Bearer ") {
            let t = tok.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(raw) = cookie {
        for part in raw.split(';') {
            if let Some(v) = part.trim().strip_prefix("gshine_session=") {
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jeton_query_bearer_cookie_et_egalite_constante() {
        assert!(constant_eq(b"abc", b"abc"));
        assert!(!constant_eq(b"abc", b"abd"));
        assert!(!constant_eq(b"abc", b"ab"));
        assert_eq!(token_from_query(Some("a=1&token=xyz"), None, None).as_deref(), Some("xyz"));
        assert_eq!(token_from_query(None, Some("Bearer tok"), None).as_deref(), Some("tok"));
        assert_eq!(token_from_query(None, None, Some("a=b; gshine_session=sid")).as_deref(), Some("sid"));
        assert_eq!(token_from_query(Some("a=1"), None, None), None);
    }
}
