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
