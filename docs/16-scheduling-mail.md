# Scheduling, mail and notifications

## Scheduling

In `routes/console.rs`:

```rust
schedule::command("queue:work --once").every_minute();
schedule::command("report:send").daily_at("09:00").weekdays();
schedule::call("prune old sessions", || async { prune().await }).hourly().without_overlapping();
schedule::call("backup", backup).cron("30 2 * * 0");
```

Times follow `app.timezone` (UTC unless set), or a task's own zone, summer time included:

```rust
schedule::command("report:send").daily_at("09:00").timezone("Europe/London");
```

Frequencies: `every_minute`, `every_five_minutes`, `every_ten_minutes`, `every_fifteen_minutes`, `every_thirty_minutes`, `hourly`, `hourly_at(17)`, `daily`, `daily_at("13:00")`, `twice_daily(1, 13)`, `weekly`, `weekly_on(1, "08:00")`, `monthly`, `monthly_on(4, "15:00")`, `weekdays`, `weekends`, `cron("...")`, `timezone("...")`.

On the server, one cron line runs whatever is due:

```text
* * * * * cd /var/www/blog && ./blog schedule:run >> /dev/null 2>&1
```

Or keep `rustvel schedule:work` running. `rustvel schedule:list` shows the tasks. Commands run as their own process; `without_overlapping` skips a run while the last is still going.

## Mail

`config/mail.toml` sets the mailer: `smtp`, `log` (writes mail to the log, the default) or `array` (kept in memory for tests).

```sh
rustvel make:mail OrderShipped
```

```rust
pub struct OrderShipped { pub order: Order }

impl Mailable for OrderShipped {
    fn build(&self) -> Message {
        Message::new()
            .subject(format!("Order {} is on its way", self.order.id))
            .html(rustvel::view::render("emails.shipped", context! { order => self.order }).unwrap_or_default())
            .text("Your order is on its way.")
    }
}

mail::to(&user.email).cc("orders@example.com").send(&OrderShipped { order }).await?;
```

To send mail without making the request wait, send it from a queued job.

## Notifications

One message, several channels:

```rust
pub struct InvoicePaid { pub amount: i64 }

impl mail::Notification for InvoicePaid {
    fn via(&self) -> Vec<mail::Channel> {
        vec![mail::Channel::Mail, mail::Channel::Database]
    }
    fn to_mail(&self) -> Option<Message> {
        Some(Message::new().subject("Invoice paid").text(format!("We received £{}.", self.amount / 100)))
    }
    fn to_database(&self) -> Option<Value> {
        Some(json_value!({ "amount": self.amount }))
    }
}

mail::notify(&user, &InvoicePaid { amount: 5000 }).await?;
```

The user model implements `mail::Notifiable` (the starter's does). Database notifications go in the `notifications` table, for an in-app list.

## Mail services

Besides SMTP, mail can go through Mailgun, Postmark or Amazon SES over their HTTP APIs:

```toml
# config/mail.toml
mailer = "postmark"

[postmark]
token = "${POSTMARK_TOKEN:}"

[mailgun]
domain = "${MAILGUN_DOMAIN:}"
secret = "${MAILGUN_SECRET:}"
endpoint = "api.mailgun.net"        # api.eu.mailgun.net in the EU

[ses]
key = "${AWS_ACCESS_KEY_ID:}"
secret = "${AWS_SECRET_ACCESS_KEY:}"
region = "eu-west-2"
```

## Markdown mail and attachments

```rust
Message::new()
    .subject("Your invoice")
    .markdown("# Thanks, Param\n\nYour invoice is attached.\n\n[View it online](https://example.com/i/7 \"button\")")
    .attach("invoice.pdf", pdf_bytes)
```

Markdown becomes a clean HTML layout (with the app's name), and stays as the plain-text part. A link titled
`"button"` is drawn as a button. `attach_as(name, content_type, bytes)` sets the type yourself.

`mail::to(&user.email).queue(&mail).await?` sends it from the queue.

## Notification channels

```rust
impl Notification for InvoicePaid {
    fn via(&self) -> Vec<Channel> {
        vec![Channel::Mail, Channel::Database, Channel::Sms, Channel::Slack, Channel::Broadcast]
    }
    fn to_sms(&self) -> Option<Sms> { Some(Sms::new(format!("Invoice {} paid", self.id))) }
    fn to_slack(&self) -> Option<Slack> { Some(Slack::new(format!("Invoice *{}* paid", self.id)).icon(":moneybag:")) }
}

impl Notifiable for User {
    fn notification_id(&self) -> i64 { self.id }
    fn route_mail(&self) -> Option<String> { Some(self.email.clone()) }
    fn route_sms(&self) -> Option<String> { self.phone.clone() }                  // +447700900123
    fn route_slack(&self) -> Option<String> { self.slack_webhook.clone() }
}
```

Text messages use `services.sms`: `twilio` or `vonage` (settings in `config/services.toml`), `log`, or `array` for
tests (`mail::sent_sms()`). Broadcast notifications go to the private channel `users.<id>` as a
`notification` event.

## Reading notifications

```rust
let unread = mail::unread_notifications(&user).await?;
mail::mark_as_read(&user, unread[0].id).await?;
mail::mark_all_as_read(&user).await?;
let all = mail::notifications(&user).await?;          // newest first, with `is_read()`
```

## Resend

```toml
mailer = "resend"

[resend]
key = "${RESEND_KEY:}"
```
