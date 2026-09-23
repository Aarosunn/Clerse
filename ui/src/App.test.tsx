import { expect, test, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import App from "./App";

// No Tauri in tests: fake the core's reply.
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => ({ message: "pong: hello from UI" })),
}));

test("ping shows the core's reply", async () => {
  render(<App />);
  fireEvent.click(screen.getByText("Ping core"));
  expect(await screen.findByText("pong: hello from UI")).toBeTruthy();
});
