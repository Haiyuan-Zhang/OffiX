/* Office AI task pane UI: chat, models, skills, diagnostics. No login. */
(function () {
  "use strict";
  const C = window.AgentClient;
  const H = window.OfficeAIHost;

  const $ = (sel) => document.querySelector(sel);
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };

  const state = {
    sessionId: localStorage.getItem("officeai.session") || null,
    streaming: false,
    abort: null,
    actionCards: new Map(),
    providerId: null,
    model: null,
    settings: null,
  };

  function setTab(name) {
    document.querySelectorAll(".tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === name));
    document.querySelectorAll(".view").forEach((v) => v.classList.toggle("active", v.id === "view-" + name));
    if (name === "models") loadProviders();
    if (name === "skills") loadSkills();
    if (name === "diag") loadDiagnostics();
  }

  function status(text, ok) {
    const node = $("#conn-status");
    node.textContent = text;
    node.className = "status " + (ok ? "ok" : "bad");
  }

  // ---------------------------------------------------------------- chat ---

  function appendMessage(role, text) {
    const list = $("#messages");
    const wrap = el("div", "msg " + role);
    const who = el("div", "who", role === "user" ? "我" : role === "assistant" ? "AI" : "系统");
    const body = el("div", "body");
    body.textContent = text || "";
    wrap.appendChild(who);
    wrap.appendChild(body);
    list.appendChild(wrap);
    list.scrollTop = list.scrollHeight;
    return body;
  }

  function appendToolChip(name, input) {
    const list = $("#messages");
    const chip = el("div", "tool");
    chip.appendChild(el("span", "tool-name", name));
    const detail = el("span", "tool-detail", shortJson(input));
    chip.appendChild(detail);
    const out = el("pre", "tool-out");
    chip.appendChild(out);
    list.appendChild(chip);
    list.scrollTop = list.scrollHeight;
    return { chip, out };
  }

  function appendActionPlan(update) {
    const list = $("#messages");
    const card = el("div", "plan");
    card.appendChild(el("div", "plan-title", "修改方案（需确认）"));
    card.appendChild(el("div", "plan-summary", update.preview.summary || update.plan.summary));
    const ul = el("ul", "plan-lines");
    (update.preview.lines || []).forEach((line) => ul.appendChild(el("li", null, line)));
    card.appendChild(ul);
    if (update.preview.warnings && update.preview.warnings.length) {
      const warn = el("div", "plan-warn", update.preview.warnings.join("；"));
      card.appendChild(warn);
    }
    const actions = el("div", "plan-actions");
    const applyBtn = el("button", "primary", "应用修改");
    const cancelBtn = el("button", "ghost", "取消");
    const resultLine = el("div", "plan-result");
    actions.appendChild(applyBtn);
    actions.appendChild(cancelBtn);
    card.appendChild(actions);
    card.appendChild(resultLine);
    list.appendChild(card);
    list.scrollTop = list.scrollHeight;

    state.actionCards.set(update.plan_id, { plan: update.plan, card, resultLine });

    applyBtn.onclick = async () => {
      applyBtn.disabled = true;
      applyBtn.textContent = "应用中…";
      try {
        const plan = Object.assign({}, update.plan, { plan_id: update.plan_id });
        const res = await H.applyPlan(plan);
        res.plan_id = update.plan_id;
        resultLine.textContent = res.applied
          ? "已写入 " + res.applied_operations + " 项修改"
          : "部分失败：" + (res.errors || []).join("；");
        resultLine.className = "plan-result " + (res.applied ? "ok" : "bad");
        await C.call("session/action_result", Object.assign({ session_id: state.sessionId }, res));
      } catch (e) {
        resultLine.textContent = "应用失败：" + String(e);
        resultLine.className = "plan-result bad";
      } finally {
        applyBtn.disabled = false;
        applyBtn.textContent = "应用修改";
      }
    };
    cancelBtn.onclick = async () => {
      resultLine.textContent = "已取消";
      resultLine.className = "plan-result";
      await C.call("session/action_result", {
        session_id: state.sessionId,
        plan_id: update.plan_id,
        applied: false,
        applied_operations: 0,
        message: "user cancelled",
      });
      cancelBtn.disabled = true;
    };
  }

  function appendPermission(update) {
    const list = $("#messages");
    const card = el("div", "perm");
    card.appendChild(el("div", "perm-msg", update.message || "Agent 请求权限"));
    const allow = el("button", "primary", "允许");
    const deny = el("button", "ghost", "拒绝");
    card.appendChild(allow);
    card.appendChild(deny);
    list.appendChild(card);
    list.scrollTop = list.scrollHeight;
    const respond = async (ok) => {
      allow.disabled = deny.disabled = true;
      card.appendChild(el("div", "perm-result", ok ? "已允许" : "已拒绝"));
      await C.call("permission/response", { correlation_id: update.correlation_id, allow: ok });
    };
    allow.onclick = () => respond(true);
    deny.onclick = () => respond(false);
  }

  async function handleClientTool(update) {
    const chip = appendToolChip(update.tool_name, update.input);
    chip.out.textContent = "在宿主中执行…";
    try {
      const code = (update.input || {}).code || "";
      const result = await H.execScript(code);
      chip.out.textContent = result.output;
      await C.call("session/tool_result", {
        session_id: state.sessionId,
        tool_call_id: update.tool_call_id,
        ok: !!result.ok,
        output: result.output,
      });
    } catch (e) {
      chip.out.textContent = "执行失败：" + String(e);
      await C.call("session/tool_result", {
        session_id: state.sessionId,
        tool_call_id: update.tool_call_id,
        ok: false,
        output: String(e),
      });
    }
  }

  async function ensureSession(force) {
    if (state.sessionId && !force) return state.sessionId;
    const ctx = await H.getContext().catch(() => ({ host_kind: H.kind }));
    const info = await C.call("session/new", {
      cwd: "",
      task_work_dir: "",
      host_kind: ctx.host_kind || H.kind,
    });
    state.sessionId = info.session_id;
    localStorage.setItem("officeai.session", state.sessionId);
    return state.sessionId;
  }

  async function send(text) {
    if (!text.trim() || state.streaming) return;
    appendMessage("user", text);
    $("#input").value = "";
    state.streaming = true;
    $("#send").disabled = true;
    $("#stop").hidden = false;
    const assistant = appendMessage("assistant", "");
    let acc = "";
    const chips = new Map();
    try {
      const sessionId = await ensureSession();
      const ctx = await H.getContext().catch(() => null);
      const params = {
        session_id: sessionId,
        content: text,
        provider: state.providerId ? { id: state.providerId, model: state.model } : undefined,
        thinking: state.settings ? state.settings.thinking : false,
        context: ctx,
      };
      state.abort = new AbortController();
      for await (const frame of C.frames("session/prompt", params, state.abort.signal)) {
        if (frame.error) {
          assistant.textContent += "\n[错误] " + (frame.error.message || "unknown");
          break;
        }
        if (frame.method === "session/update" && frame.params && frame.params.update) {
          const u = frame.params.update;
          if (u.type === "agent_message_chunk") {
            acc += (u.content && u.content.text) || u.text || "";
            assistant.textContent = acc;
            assistant.parentElement.scrollIntoView({ block: "end" });
          } else if (u.type === "agent_thought_chunk") {
            renderThought(u);
          } else if (u.type === "tool_call" && u.status !== "requires_client") {
            chips.set(u.tool_call_id, appendToolChip(u.tool_name, u.input));
          } else if (u.type === "tool_call_update") {
            const chip = chips.get(u.tool_call_id);
            if (chip) chip.out.textContent = u.output || u.status;
          } else if (u.type === "permission_request") {
            appendPermission(u);
          } else if (u.type === "action_plan") {
            appendActionPlan(u);
          } else if (u.type === "_error") {
            assistant.textContent = acc + "\n[错误] " + u.message;
          }
        }
        if (u && u.type === "tool_call" && u.status === "requires_client") {
          // handled below via update payload
        }
        const update = frame.params && frame.params.update;
        if (update && update.type === "tool_call" && update.status === "requires_client") {
          chips.set(update.tool_call_id, {});
          await handleClientTool(update);
        }
      }
    } catch (e) {
      assistant.textContent = acc + "\n[连接失败] " + String(e);
    } finally {
      state.streaming = false;
      state.abort = null;
      $("#send").disabled = false;
      $("#stop").hidden = true;
    }
  }

  function renderThought(update) {
    const list = $("#messages");
    let box = $("#thought-box");
    if (!box) {
      box = el("div", "thought");
      box.id = "thought-box";
      list.appendChild(box);
    }
    box.textContent += (update.content && update.content.text) || "";
    list.scrollTop = list.scrollHeight;
  }

  // -------------------------------------------------------------- models ---

  async function loadProviders() {
    const box = $("#providers");
    box.innerHTML = "";
    let providers = [];
    try {
      const res = await C.call("model/custom/list", {});
      providers = res.providers || [];
    } catch (e) {
      box.appendChild(el("div", "muted", "读取失败：" + e));
      return;
    }
    providers.forEach((p) => {
      const card = el("div", "provider");
      const head = el("div", "provider-head");
      head.appendChild(el("strong", null, p.name));
      head.appendChild(el("span", "tag", p.kind));
      head.appendChild(el("span", "tag " + (p.enabled ? "on" : "off"), p.enabled ? "启用" : "停用"));
      if (p.has_api_key) head.appendChild(el("span", "tag on", "已配置密钥"));
      card.appendChild(head);
      card.appendChild(el("div", "muted", p.base_url));
      card.appendChild(el("div", "muted", (p.models || []).map((m) => m.id).join(", ") || "未声明模型"));
      const actions = el("div", "row");
      const use = el("button", "ghost", "设为当前");
      use.onclick = async () => {
        state.providerId = p.id;
        const first = (p.models || []).find((m) => m.enabled) || (p.models || [])[0];
        state.model = p.default_model || (first && first.id) || null;
        await C.call("settings/update", { provider_id: p.id, model: state.model || "" });
        updateStatusLine();
        loadProviders();
      };
      actions.appendChild(use);
      const probe = el("button", "ghost", "测试");
      probe.onclick = async () => {
        probe.disabled = true;
        try {
          const h = await C.call("model/custom/health", { id: p.id });
          card.appendChild(el("div", h.ok ? "ok-text" : "bad-text",
            (h.ok ? "可用 " : "不可用 ") + h.latency_ms + "ms " + (h.models || []).join(",")));
        } catch (e) {
          card.appendChild(el("div", "bad-text", String(e)));
        } finally { probe.disabled = false; }
      };
      actions.appendChild(probe);
      const del = el("button", "ghost danger", "删除");
      del.onclick = async () => {
        if (!confirm("删除模型服务 " + p.name + "？")) return;
        await C.call("model/custom/remove", { id: p.id });
        loadProviders();
      };
      actions.appendChild(del);
      card.appendChild(actions);
      box.appendChild(card);
    });

    const form = el("div", "provider add");
    form.innerHTML =
      '<div class="row"><input id="p-name" placeholder="名称，如 DeepSeek"/></div>' +
      '<div class="row"><select id="p-kind"><option value="openai">OpenAI 兼容</option><option value="ollama">Ollama</option><option value="mock">本地模拟</option></select></div>' +
      '<div class="row"><input id="p-url" placeholder="Base URL，如 https://api.deepseek.com/v1"/></div>' +
      '<div class="row"><input id="p-key" type="password" placeholder="API Key（存入系统凭据库）"/></div>' +
      '<div class="row"><input id="p-models" placeholder="模型，逗号分隔，如 deepseek-chat"/></div>';
    const add = el("button", "primary", "添加模型服务");
    add.onclick = async () => {
      const name = $("#p-name").value.trim();
      const base = $("#p-url").value.trim();
      const models = $("#p-models").value.split(",").map((s) => s.trim()).filter(Boolean)
        .map((m) => ({ id: m, enabled: true }));
      if (!name) return alert("请填写名称");
      try {
        await C.call("model/custom/add", {
          name,
          kind: $("#p-kind").value,
          base_url: base,
          api_key: $("#p-key").value.trim() || undefined,
          models,
          default_model: models[0] ? models[0].id : undefined,
        });
        loadProviders();
      } catch (e) { alert(String(e)); }
    };
    form.appendChild(add);
    box.appendChild(form);
  }

  function updateStatusLine() {
    const node = $("#model-line");
    node.textContent = (state.providerId ? "模型：" + state.providerId : "模型：未选择") +
      (state.model ? " / " + state.model : "");
  }

  // -------------------------------------------------------------- skills ---

  async function loadSkills() {
    const box = $("#skills");
    box.innerHTML = "";
    try {
      const res = await C.call("skill/catalog", {});
      (res.skills || []).forEach((s) => {
        const card = el("div", "skill");
        card.appendChild(el("strong", null, s.display_name || s.name));
        card.appendChild(el("div", "muted", s.summary || s.description));
        const toggle = el("button", "ghost", "启用/停用");
        toggle.onclick = async () => {
          await C.call("skill/toggle", { name: s.name, enabled: s.source !== "local" });
          loadSkills();
        };
        card.appendChild(toggle);
        box.appendChild(card);
      });
      if (!(res.skills || []).length) {
        box.appendChild(el("div", "muted", "还没有安装技能。把技能包放到数据目录 skills/ 下，或使用命令行导入。"));
      }
    } catch (e) {
      box.appendChild(el("div", "muted", "读取失败：" + e));
    }
  }

  // ---------------------------------------------------------- diagnostics ---

  async function loadDiagnostics() {
    const statusBox = $("#diag-status");
    const logBox = $("#diag-log");
    try {
      const s = await C.call("diagnostics/status", {});
      statusBox.textContent = JSON.stringify(s, null, 2);
      const logs = await C.call("diagnostics/logs", { max_bytes: 20000 });
      logBox.textContent = (logs.lines || []).slice(-80).join("\n");
    } catch (e) {
      statusBox.textContent = "读取失败：" + e;
    }
  }

  // ---------------------------------------------------------------- boot ---

  async function boot() {
    setTab("chat");
    document.querySelectorAll(".tab").forEach((t) => (t.onclick = () => setTab(t.dataset.tab)));
    $("#send").onclick = () => send($("#input").value);
    $("#stop").onclick = () => { if (state.abort) state.abort.abort(); };
    $("#input").addEventListener("keydown", (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter") send($("#input").value);
    });
    $("#new-session").onclick = async () => {
      state.sessionId = null;
      await ensureSession(true);
      $("#messages").innerHTML = "";
    };

    H.init && (await H.init().catch(() => {}));
    try {
      const info = await C.bootstrap();
      status("已连接 " + (info.version || "") + " · " + H.kind, true);
      const settings = await C.call("settings/get", {});
      state.settings = settings.settings || {};
      const providers = await C.call("model/custom/list", {});
      const list = providers.providers || [];
      state.providerId = state.settings.provider_id || (list[0] && list[0].id) || null;
      state.model = state.settings.model || null;
      updateStatusLine();
      state.sessionId = await ensureSession(false);
    } catch (e) {
      status("未连接本地 Agent：" + e, false);
    }
  }

  function shortJson(obj) {
    try {
      const s = JSON.stringify(obj);
      return s.length > 60 ? s.slice(0, 60) + "…" : s;
    } catch (e) { return ""; }
  }

  document.addEventListener("DOMContentLoaded", boot);
})();