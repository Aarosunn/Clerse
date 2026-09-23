import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Pong } from "./bindings/Pong";

export default function App() {
  const [reply, setReply] = useState("");

  async function ping() {
    const pong = await invoke<Pong>("ping", { message: "hello from UI" });
    setReply(pong.message);
  }

  return (
    <main>
      <button onClick={ping}>Ping core</button>
      <p>{reply}</p>
    </main>
  );
}
