import { Head, useForm } from "@inertiajs/react";
import { QRCodeSVG } from "qrcode.react";

import { Field } from "@/components/field";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import AppLayout from "@/layouts/app-layout";
import { useValidatedForm } from "@/lib/forms";
import { confirmTwoFactorSchema, updatePasswordSchema } from "@/types/generated";

interface Props {
  two_factor: { enabled: boolean; recovery_codes_left: number; setup: { secret: string; uri: string } | null };
  /** Shown once, right after two-factor is confirmed or the codes are renewed. */
  recovery_codes: string[];
}

function Password() {
  const form = useValidatedForm(updatePasswordSchema, { current_password: "", password: "", password_confirmation: "" });
  const set = (key: "current_password" | "password" | "password_confirmation") => (e: React.ChangeEvent<HTMLInputElement>) => form.setData(key, e.target.value);

  return (
    <Card>
      <CardHeader>
        <CardTitle>Password</CardTitle>
        <CardDescription>Use a long one you don't use anywhere else.</CardDescription>
      </CardHeader>
      <CardContent>
        <form className="grid gap-4" onSubmit={form.send("put", "/account/password", { reset: ["current_password", "password", "password_confirmation"] })} noValidate>
          <Field label="Current password" type="password" autoComplete="current-password" value={form.data.current_password} onChange={set("current_password")} error={form.errors.current_password} />
          <Field label="New password" type="password" autoComplete="new-password" value={form.data.password} onChange={set("password")} error={form.errors.password} />
          <Field label="Confirm new password" type="password" autoComplete="new-password" value={form.data.password_confirmation} onChange={set("password_confirmation")} error={form.errors.password_confirmation} />
          <div>
            <Button disabled={form.processing}>Change password</Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

function RecoveryCodes({ codes }: { codes: string[] }) {
  if (codes.length === 0) return null;
  return (
    <div className="rounded-md border border-border bg-muted p-4">
      <p className="mb-2 text-sm font-medium">Keep these recovery codes somewhere safe. Each works once, and they won't be shown again.</p>
      <ul className="grid grid-cols-2 gap-1 font-mono text-sm">
        {codes.map((code) => (
          <li key={code}>{code}</li>
        ))}
      </ul>
    </div>
  );
}

function TwoFactor({ state, codes }: { state: Props["two_factor"]; codes: string[] }) {
  const confirm = useValidatedForm(confirmTwoFactorSchema, { code: "" });
  const start = useForm({});
  const renew = useForm({});
  const off = useForm({ password: "" });

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          Two-factor sign in <Badge variant={state.enabled ? "success" : "default"}>{state.enabled ? "On" : "Off"}</Badge>
        </CardTitle>
        <CardDescription>Ask for a code from an authenticator app when you sign in.</CardDescription>
      </CardHeader>
      <CardContent className="grid gap-4">
        <RecoveryCodes codes={codes} />

        {!state.enabled && !state.setup && (
          <form onSubmit={(e) => { e.preventDefault(); start.post("/account/two-factor"); }}>
            <Button disabled={start.processing}>Set up</Button>
          </form>
        )}

        {state.setup && (
          <div className="grid gap-4 sm:grid-cols-[auto_1fr]">
            <div className="w-fit rounded-md bg-white p-3">
              <QRCodeSVG value={state.setup.uri} size={160} />
            </div>
            <form className="grid content-start gap-3" onSubmit={confirm.send("post", "/account/two-factor/confirm")} noValidate>
              <p className="text-sm text-muted-foreground">
                Scan the code with your authenticator app, or type this key: <span className="font-mono text-foreground">{state.setup.secret}</span>
              </p>
              <Field label="Code from the app" inputMode="numeric" autoComplete="one-time-code" value={confirm.data.code} onChange={(e) => confirm.setData("code", e.target.value)} error={confirm.errors.code} />
              <div>
                <Button disabled={confirm.processing}>Turn on</Button>
              </div>
            </form>
          </div>
        )}

        {state.enabled && (
          <>
            <p className="text-sm text-muted-foreground">{state.recovery_codes_left} recovery codes left.</p>
            <div className="flex flex-wrap items-end gap-3">
              <form onSubmit={(e) => { e.preventDefault(); renew.post("/account/two-factor/recovery-codes"); }}>
                <Button variant="outline" disabled={renew.processing}>New recovery codes</Button>
              </form>
              <form className="flex items-end gap-2" onSubmit={(e) => { e.preventDefault(); off.delete("/account/two-factor", { onFinish: () => off.reset() }); }}>
                <Field label="Password, to turn it off" type="password" autoComplete="current-password" value={off.data.password} onChange={(e) => off.setData("password", e.target.value)} error={off.errors.password} />
                <Button variant="destructive" disabled={off.processing}>Turn off</Button>
              </form>
            </div>
          </>
        )}
      </CardContent>
    </Card>
  );
}

export default function Security({ two_factor, recovery_codes }: Props) {
  return (
    <AppLayout title="Security">
      <Head title="Security" />
      <div className="grid max-w-2xl gap-6">
        <Password />
        <TwoFactor state={two_factor} codes={recovery_codes} />
      </div>
    </AppLayout>
  );
}
