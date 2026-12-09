use rustvel::prelude::*;

pub struct WelcomeMail {
    pub name: String,
}

impl Mailable for WelcomeMail {
    fn build(&self) -> Message {
        let app: String = config("app.name");
        Message::new()
            .subject(format!("Welcome to {app}"))
            .text(format!("Hi {},\n\nThanks for joining {app}.", self.name))
    }
}

pub struct VerifyEmailMail {
    pub link: String,
}

impl Mailable for VerifyEmailMail {
    fn build(&self) -> Message {
        Message::new()
            .subject("Verify your email address")
            .text(format!("Please confirm your email address: {}\n\nThe link works for 60 minutes.", self.link))
    }
}

pub struct ResetPasswordMail {
    pub link: String,
}

impl Mailable for ResetPasswordMail {
    fn build(&self) -> Message {
        let html = rustvel::view::render("emails.reset-password", context! { link => self.link }).unwrap_or_default();
        Message::new()
            .subject("Reset your password")
            .text(format!("Reset your password here: {}\n\nThe link works for 60 minutes.", self.link))
            .html(html)
    }
}
