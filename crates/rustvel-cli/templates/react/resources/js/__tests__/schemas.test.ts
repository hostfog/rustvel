import { describe, expect, it } from "vitest";

import { loginSchema, registerSchema, updatePasswordSchema } from "@/types/generated";

/** The schemas are generated from the Rust request rules, so these check that the rules came across. */
describe("generated schemas", () => {
  it("login needs an email and a password", () => {
    const result = loginSchema.safeParse({ email: "nope", password: "" });
    expect(result.success).toBe(false);
    const fields = result.success ? [] : result.error.issues.map((i) => i.path[0]);
    expect(fields).toContain("email");
    expect(fields).toContain("password");
    expect(loginSchema.safeParse({ email: "ann@example.com", password: "secret" }).success).toBe(true);
  });

  it("register checks length and confirmation like the server", () => {
    const short = registerSchema.safeParse({ name: "Ann", email: "ann@example.com", password: "short", password_confirmation: "short" });
    expect(short.success).toBe(false);
    const mismatch = registerSchema.safeParse({ name: "Ann", email: "ann@example.com", password: "longenough", password_confirmation: "different" });
    expect(mismatch.success ? [] : mismatch.error.issues.map((i) => i.path[0])).toContain("password");
    expect(registerSchema.safeParse({ name: "Ann", email: "ann@example.com", password: "longenough", password_confirmation: "longenough" }).success).toBe(true);
  });

  it("uses the server's wording for messages", () => {
    const result = updatePasswordSchema.safeParse({ current_password: "", password: "", password_confirmation: "" });
    const message = result.success ? "" : result.error.issues.find((i) => i.path[0] === "current_password")?.message;
    expect(message).toBe("The current password field is required.");
  });
});
