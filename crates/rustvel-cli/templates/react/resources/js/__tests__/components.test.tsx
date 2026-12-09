import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

describe("cn", () => {
  it("lets later Tailwind classes win", () => {
    expect(cn("px-2 py-1", "px-4")).toBe("py-1 px-4");
    expect(cn("a", false && "b", undefined, "c")).toBe("a c");
  });
});

describe("Button", () => {
  it("renders its variant and passes props on", () => {
    render(<Button variant="destructive" disabled>Delete</Button>);
    const button = screen.getByRole("button", { name: "Delete" });
    expect(button).toBeDisabled();
    expect(button.className).toContain("bg-destructive");
  });
});

describe("Field", () => {
  it("labels the input and links its error", () => {
    render(<Field label="Email" error="The email field is required." />);
    const input = screen.getByLabelText("Email");
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByRole("alert")).toHaveTextContent("The email field is required.");
    expect(input.getAttribute("aria-describedby")).toBe(screen.getByRole("alert").id);
  });

  it("shows the hint until there's an error", () => {
    const { rerender } = render(<Field label="Password" hint="At least 8 characters." />);
    expect(screen.getByText("At least 8 characters.")).toBeInTheDocument();
    rerender(<Field label="Password" hint="At least 8 characters." error="Too short." />);
    expect(screen.queryByText("At least 8 characters.")).not.toBeInTheDocument();
  });
});
