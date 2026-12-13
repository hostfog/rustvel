// Your middleware goes here. Any `async fn(HttpRequest, Next) -> impl IntoResponse` is one:
//
// pub async fn admin(req: HttpRequest, next: Next) -> Result {
//     if !is_admin().await? {
//         abort!(403);
//     }
//     Ok(next.run(req).await)
// }
