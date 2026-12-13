import { describe, expect, it } from "vitest";

import { createTokenSchema, loginSchema, registerSchema } from "@/types/generated";

/** The schemas are generated from the Rust request rules, so these check that the rules came across. */
describe("generated schemas", () => {
  it("login needs an email and a password", () => {
    const result = loginSchema.safeParse({ email: "nope", password: "" });
    expect(result.success).toBe(false);
    expect(result.success ? [] : result.error.issues.map((i) => i.path[0])).toEqual(expect.arrayContaining(["email", "password"]));
    expect(loginSchema.safeParse({ email: "ann@example.com", password: "secret" }).success).toBe(true);
  });

  it("register checks length and confirmation like the server", () => {
    const ok = { name: "Ann", email: "ann@example.com", password: "longenough", password_confirmation: "longenough" };
    expect(registerSchema.safeParse(ok).success).toBe(true);
    expect(registerSchema.safeParse({ ...ok, password: "short", password_confirmation: "short" }).success).toBe(false);
    const mismatch = registerSchema.safeParse({ ...ok, password_confirmation: "different" });
    expect(mismatch.success ? [] : mismatch.error.issues.map((i) => i.message)).toContain("The password field confirmation does not match.");
  });

  it("tokens need a name", () => {
    expect(createTokenSchema.safeParse({ name: "" }).success).toBe(false);
    expect(createTokenSchema.safeParse({ name: "CI" }).success).toBe(true);
  });
});
