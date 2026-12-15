/* Office AI - local agent client (JSON-RPC over POST /interact, SSE frames). */
(function (global) {
  "use strict";

  const Client = {
    token: null,
    port: null,
    version: null,
    protocol: null,
    connected: false,
    listeners: [],

    onStatus(fn) { this.listeners.push(fn); },
    _status(ok, detail) {
      this.connected = ok;
      this.listeners.forEach((fn) => {
        try { fn(ok, detail); } catch (e) { /* ignore */ }
      });
    },

    async bootstrap(retries = 30) {
      for (let i = 0; i < retries; i++) {
        try {
          const resp = await fetch("/v1/bootstrap", { cache: "no-store" });
          if (!resp.ok) throw new Error("bootstrap " + resp.status);
          const info = await resp.json();
          this.token = info.token;
          this.port = info.port;
          this.version = info.version;
          this.protocol = info.protocol_version;
          this._status(true, info);
          return info;
        } catch (e) {
          await new Promise((r) => setTimeout(r, 500));
        }
      }
      this._status(false, "无法连接本地 Agent（officeai-agent 未启动？）");
      throw new Error("agent unavailable");
    },

    headers() {
      return {
        "Content-Type": "application/json",
        "Accept": "text/event-stream",
        "X-Agent-Token": this.token || "",
        "X-Host-Kind": (global.OfficeAIHost && global.OfficeAIHost.kind) || "unknown",
      };
    },

    /** Low-level streaming call. Returns an async iterator of JSON-RPC frames. */
    async *frames(method, params, signal) {
      const resp = await fetch("/interact", {
        method: "POST",
        headers: this.headers(),
        body: JSON.stringify({ jsonrpc: "2.0", id: Date.now(), method, params: params || {} }),
        signal,
      });
      if (resp.status === 401) {
        await this.bootstrap(1);
        throw new Error("agent token expired, re-bootstrapped");
      }
      if (!resp.body) throw new Error("empty response");
      const reader = resp.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        let idx;
        while ((idx = buffer.indexOf("\n\n")) >= 0) {
          const chunk = buffer.slice(0, idx);
          buffer = buffer.slice(idx + 2);
          for (const line of chunk.split("\n")) {
            if (!line.startsWith("data:")) continue;
            const data = line.slice(5).trim();
            if (!data) continue;
            try { yield JSON.parse(data); } catch (e) { /* skip malformed frame */ }
          }
        }
      }
    },

    /** Single-shot RPC: returns the JSON-RPC result or throws. */
    async call(method, params) {
      let result = null;
      let error = null;
      for await (const frame of this.frames(method, params)) {
        if (frame.error) error = frame.error;
        if (frame.result) result = frame.result;
      }
      if (error) {
        const err = new Error(error.message || "rpc error");
        err.code = error.code;
        throw err;
      }
      return result;
    },

    async health() {
      const resp = await fetch("/v1/health", { headers: { "X-Agent-Token": this.token || "" } });
      return resp.json();
    },
  };

  global.AgentClient = Client;
})(window);