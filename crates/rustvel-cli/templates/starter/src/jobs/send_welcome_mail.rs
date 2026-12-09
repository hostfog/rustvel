use rustvel::prelude::*;

use crate::mail::WelcomeMail;
use crate::models::User;

#[derive(Serialize, Deserialize)]
pub struct SendWelcomeMail {
    pub user_id: i64,
}

impl Job for SendWelcomeMail {
    const NAME: &'static str = "send_welcome_mail";

    async fn handle(self) -> JobResult {
        let user = User::find_or_fail(self.user_id).await?;
        mail::to(&user.email).send(&WelcomeMail { name: user.name }).await
    }
}
