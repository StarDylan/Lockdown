use super::*;
use serde_json::json;

fn token(claims: Value) -> String {
    format!(
        "e30.{}.sig",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap())
    )
}

#[test]
fn checks_the_id_token() {
    let good = json!({"iss": "https://id.example/", "aud": ["lockdown"], "exp": 2000, "nonce": "n1", "sub": "u1"});
    let t = token(good);
    assert!(check_id_token(&t, "https://id.example", "lockdown", "n1", 1000).is_ok());
    assert!(check_id_token(&t, "https://evil.example", "lockdown", "n1", 1000).is_err());
    assert!(check_id_token(&t, "https://id.example", "other", "n1", 1000).is_err());
    assert!(check_id_token(&t, "https://id.example", "lockdown", "n2", 1000).is_err());
    assert!(check_id_token(&t, "https://id.example", "lockdown", "n1", 5000).is_err());
}

#[test]
fn pkce_matches_rfc_7636_example() {
    assert_eq!(
        pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn groups_as_list_or_string() {
    assert_eq!(
        strings(&json!(["a", "lockdown-admin"])),
        ["a", "lockdown-admin"]
    );
    assert_eq!(strings(&json!("a lockdown-admin")), ["a", "lockdown-admin"]);
}
