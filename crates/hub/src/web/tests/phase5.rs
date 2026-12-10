//! API tokens on the person's page.

use super::*;

fn token_in(body: &str) -> String {
    let at = body.find("value=\"ldk_").expect("the token is shown") + 7;
    body[at..].split('"').next().unwrap().to_string()
}

#[tokio::test]
async fn people_make_and_revoke_their_own_tokens() {
    let h = hub().await;
    // Sam is person 2.
    let page = h.get("/people/2", &h.member).await.body;
    assert!(page.contains("/people/2/tokens"));
    assert_eq!(
        h.get("/people/1/tokens", &h.member).await.status,
        StatusCode::FORBIDDEN
    );

    let empty = h.post("/people/2/tokens", &h.member, "name=+").await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);
    let made = h
        .post("/people/2/tokens", &h.member, "name=Laptop+script")
        .await;
    assert_eq!(made.status, StatusCode::OK);
    assert!(made.body.contains("Laptop script is ready"));
    let token = token_in(&made.body);
    let who = db::api_token_person(&h.state.engine.db, &token, 0)
        .await
        .unwrap();
    assert_eq!(who.unwrap().name, "Sam");

    // The list shows it without the token.
    let list = h.get("/people/2/tokens", &h.member).await.body;
    assert!(list.contains("Laptop script") && !list.contains(&token));

    // An admin can see and revoke Sam's tokens, but not make one as Sam.
    assert_eq!(
        h.get("/people/2/tokens", &h.admin).await.status,
        StatusCode::OK
    );
    let as_sam = h.post("/people/2/tokens", &h.admin, "name=Mine").await;
    assert_eq!(as_sam.status, StatusCode::FORBIDDEN);
    let id = db::api_tokens(&h.state.engine.db, 2).await.unwrap()[0].id;
    // Not through someone else's page.
    h.post(&format!("/people/1/tokens/{id}/delete"), &h.admin, "")
        .await;
    assert_eq!(
        db::api_tokens(&h.state.engine.db, 2).await.unwrap().len(),
        1
    );
    let gone = h
        .post(&format!("/people/2/tokens/{id}/delete"), &h.admin, "")
        .await;
    assert_eq!(gone.location, "/people/2/tokens");
    let who = db::api_token_person(&h.state.engine.db, &token, 0)
        .await
        .unwrap();
    assert!(who.is_none());
}
