/* OffiX task pane UI: chat, models, skills, diagnostics. No login. */
(function () {
  "use strict";
  const C = window.AgentClient;
  const H = window.OffiXHost;

  const $ = (sel) => document.querySelector(sel);
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };

  const state = {
    sessionId: localStorage.getItem("offix.session") || null,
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
    const head = el("div", "plan-head");
    const arrow = el("span", "plan-arrow", "▾");
    const title = el("span", "plan-title", "修改方案（需确认）");
    const statusEl = el("span", "plan-status", "待确认");
    head.appendChild(arrow);
    head.appendChild(title);
    head.appendChild(statusEl);
    card.appendChild(head);

    const body = el("div", "plan-body");
    body.appendChild(el("div", "plan-summary", update.preview.summary || update.plan.summary));
    const ul = el("ul", "plan-lines");
    (update.preview.lines || []).forEach((line) => ul.appendChild(el("li", null, line)));
    body.appendChild(ul);
    if (update.preview.warnings && update.preview.warnings.length) {
      body.appendChild(el("div", "plan-warn", update.preview.warnings.join("；")));
    }
    const actions = el("div", "plan-actions");
    const applyBtn = el("button", "primary", "应用修改");
    const cancelBtn = el("button", "ghost", "取消");
    actions.appendChild(applyBtn);
    actions.appendChild(cancelBtn);
    body.appendChild(actions);
    card.appendChild(body);

    let collapsed = false;
    function setCollapsed(value) {
      collapsed = !!value;
      card.classList.toggle("collapsed", collapsed);
      arrow.textContent = collapsed ? "▸" : "▾";
    }
    head.title = "点击折叠/展开修改方案";
    head.onclick = () => setCollapsed(!collapsed);

    list.appendChild(card);
    list.scrollTop = list.scrollHeight;

    state.actionCards.set(update.plan_id, { plan: update.plan, card, statusEl });

    applyBtn.onclick = async () => {
      applyBtn.disabled = true;
      cancelBtn.disabled = true;
      applyBtn.textContent = "应用中…";
      statusEl.textContent = "应用中…";
      statusEl.className = "plan-status";
      try {
        const plan = Object.assign({}, update.plan, { plan_id: update.plan_id });
        const res = await H.applyPlan(plan);
        res.plan_id = update.plan_id;
        const ok = !!res.applied;
        const message = ok
          ? "已写入 " + res.applied_operations + " 项修改"
          : "部分失败：" + (res.errors || []).join("；");
        statusEl.textContent = message;
        statusEl.className = "plan-status " + (ok ? "ok" : "bad");
        if (ok) applyBtn.textContent = "已应用";
        else {
          applyBtn.disabled = false;
          cancelBtn.disabled = false;
          applyBtn.textContent = "应用修改";
        }
        await C.call("session/action_result", Object.assign({ session_id: state.sessionId }, res));
      } catch (e) {
        statusEl.textContent = "应用失败：" + String(e);
        statusEl.className = "plan-status bad";
        applyBtn.disabled = false;
        cancelBtn.disabled = false;
        applyBtn.textContent = "应用修改";
      } finally {
        setCollapsed(true);
      }
    };
    cancelBtn.onclick = async () => {
      cancelBtn.disabled = true;
      applyBtn.disabled = true;
      statusEl.textContent = "已取消";
      statusEl.className = "plan-status";
      setCollapsed(true);
      try {
        await C.call("session/action_result", {
          session_id: state.sessionId,
          plan_id: update.plan_id,
          applied: false,
          applied_operations: 0,
          message: "user cancelled",
        });
      } catch (e) {
        statusEl.textContent = "已取消（同步失败）";
        statusEl.className = "plan-status bad";
      }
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

  function toolStatus(update) {
    const name = (update && update.tool_name) || "";
    if (name === "host_jsa_exec") return "正在读取文档数据…";
    if (name === "propose_action_plan") return "正在生成修改方案…";
    if (name === "list_dir" || name === "read_file" || name === "glob" || name === "grep") return "正在查阅资料…";
    if (name === "write" || name === "edit") return "正在整理文件…";
    if (name === "todo_write") return "正在更新任务进度…";
    if (name === "activate_skill") return "正在加载技能…";
    return "正在执行…";
  }

  async function handleClientTool(update, sessionId) {
    const sid = sessionId || state.sessionId;
    try {
      const code = (update.input || {}).code || "";
      const result = await H.execScript(code);
      await C.call("session/tool_result", {
        session_id: sid,
        tool_call_id: update.tool_call_id,
        ok: !!result.ok,
        output: result.output,
      });
    } catch (e) {
      try {
        await C.call("session/tool_result", {
          session_id: sid,
          tool_call_id: update.tool_call_id,
          ok: false,
          output: String(e),
        });
      } catch (_) { /* ignore */ }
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
    localStorage.setItem("offix.session", state.sessionId);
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
    let showingText = false;

    function showStatus(label) {
      showingText = false;
      acc = "";
      assistant.textContent = "";
      assistant.appendChild(el("span", "muted", label));
    }

    function appendText(chunk) {
      if (!chunk) return;
      if (!showingText) {
        assistant.textContent = "";
        showingText = true;
      }
      acc += chunk;
      assistant.textContent = acc;
      assistant.parentElement.scrollIntoView({ block: "end" });
    }

    showStatus("正在处理…");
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
          assistant.textContent = acc + "\n[错误] " + (frame.error.message || "unknown");
          showingText = true;
          break;
        }
        if (frame.method !== "session/update" || !frame.params || !frame.params.update) continue;
        const update = frame.params.update;
        if (update.type === "agent_message_chunk") {
          appendText((update.content && update.content.text) || update.text || "");
        } else if (update.type === "agent_thought_chunk") {
          // 思考/推理过程不在界面显示
        } else if (update.type === "tool_call") {
          showStatus(toolStatus(update));
          if (update.status === "requires_client") {
            await handleClientTool(update, sessionId);
          }
        } else if (update.type === "tool_call_update") {
          // 工具调用细节不显示，仅保留状态提示
        } else if (update.type === "permission_request") {
          appendPermission(update);
        } else if (update.type === "action_plan") {
          appendActionPlan(update);
        } else if (update.type === "_error") {
          assistant.textContent = acc + "\n[错误] " + (update.message || "unknown");
          showingText = true;
        } else if (update.type === "_turn_finished") {
          const stop = update.stop_reason || "";
          if (stop === "max_iterations") {
            acc = "";
            showingText = true;
            assistant.textContent = "已达到单轮最大执行步数上限，任务尚未完成。可以回复“继续”让我接着处理。";
          } else if (!showingText && update.assistant_text) {
            acc = update.assistant_text;
            showingText = true;
            assistant.textContent = acc;
          }
        }
      }
    } catch (e) {
      const aborted = e && e.name === "AbortError";
      assistant.textContent = acc + (aborted ? "\n[已停止]" : "\n[连接失败] " + String(e));
      showingText = true;
    } finally {
      state.streaming = false;
      state.abort = null;
      $("#send").disabled = false;
      $("#stop").hidden = true;
      if (!showingText) {
        const wrap = assistant.parentElement;
        if (wrap && wrap.parentElement) wrap.parentElement.removeChild(wrap);
      }
    }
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
      if (p.kind !== "mock") {
        head.appendChild(el("span", "tag " + (p.has_api_key ? "on" : "off"),
          p.has_api_key ? "已配置密钥" : "未配置密钥"));
      }
      card.appendChild(head);
      card.appendChild(el("div", "muted", p.base_url));
      card.appendChild(el("div", "muted", (p.models || []).map((m) => m.id).join(", ") || "未声明模型"));
      if (p.kind !== "mock") {
        const keyRow = el("div", "row");
        const keyInput = el("input");
        keyInput.type = "password";
        keyInput.placeholder = p.has_api_key ? "更新 API Key（保存到本地配置文件）" : "输入 API Key（保存到本地配置文件）";
        const keyBtn = el("button", "ghost", "保存密钥");
        keyBtn.onclick = async () => {
          const val = keyInput.value.trim();
          if (!val) return alert("请填写 API Key");
          keyBtn.disabled = true;
          try {
            await C.call("model/custom/update", { id: p.id, api_key: val });
            keyInput.value = "";
            loadProviders();
          } catch (e) {
            alert("保存失败：" + String(e));
            keyBtn.disabled = false;
          }
        };
        keyRow.appendChild(keyInput);
        keyRow.appendChild(keyBtn);
        card.appendChild(keyRow);
      }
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
      '<div class="row"><input id="p-key" type="password" placeholder="API Key（保存到本地配置文件）"/></div>' +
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

  const HOST_NAMES = {
    "wps-writer": "文字",
    "ms-word": "文字",
    "wps-spreadsheet": "表格",
    "ms-excel": "表格",
    "wps-presentation": "演示",
    "ms-powerpoint": "演示",
  };

  function currentHostKind() {
    return (H && H.kind) || "unknown";
  }

  function hostLabel(kind) {
    return HOST_NAMES[kind] || "通用";
  }

  function terminalLabel(term) {
    const t = String(term || "").toLowerCase();
    if (t.indexOf("excel") >= 0 || t.indexOf("spreadsheet") >= 0 || t.indexOf("sheet") >= 0 || t === "et" || t.indexOf("表格") >= 0) return "表格";
    if (t.indexOf("ppt") >= 0 || t.indexOf("powerpoint") >= 0 || t.indexOf("presentation") >= 0 || t.indexOf("slide") >= 0 || t === "wpp" || t.indexOf("演示") >= 0) return "演示";
    if (t.indexOf("word") >= 0 || t.indexOf("writer") >= 0 || t.indexOf("文字") >= 0 || t.indexOf("文档") >= 0) return "文字";
    return term;
  }

  function fileToBase64(file) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onerror = () => reject(new Error("读取文件失败"));
      reader.onload = () => {
        const bytes = new Uint8Array(reader.result);
        let binary = "";
        const chunk = 0x8000;
        for (let i = 0; i < bytes.length; i += chunk) {
          binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
        }
        resolve(btoa(binary));
      };
      reader.readAsArrayBuffer(file);
    });
  }

  async function installSkillFile(file, replace) {
    const b64 = await fileToBase64(file);
    return C.call("skill/upload", {
      filename: file.name,
      content_base64: b64,
      replace: !!replace,
    });
  }

  async function uploadSkill() {
    const input = $("#skill-file");
    const msg = $("#skill-upload-msg");
    const btn = $("#skill-upload-btn");
    const file = input.files && input.files[0];
    if (!file) {
      msg.className = "muted bad-text";
      msg.textContent = "请先选择技能文件（SKILL.md 或 .zip 技能包）";
      return;
    }
    if (file.size > 5 * 1024 * 1024) {
      msg.className = "muted bad-text";
      msg.textContent = "技能文件过大，最大 5 MB";
      return;
    }
    btn.disabled = true;
    msg.className = "muted";
    msg.textContent = "正在安装…";
    try {
      let res;
      try {
        res = await installSkillFile(file, false);
      } catch (e) {
        if (/already exists/i.test(String(e && e.message ? e.message : e))) {
          if (!confirm("同名技能已存在，是否覆盖安装？")) {
            msg.className = "muted";
            msg.textContent = "已取消安装";
            return;
          }
          res = await installSkillFile(file, true);
        } else {
          throw e;
        }
      }
      const skill = (res && res.skill) || {};
      input.value = "";
      msg.className = "muted ok-text";
      msg.textContent = "已安装并启用技能：" + (skill.display_name || skill.name || file.name);
      await loadSkills();
    } catch (e) {
      msg.className = "muted bad-text";
      msg.textContent = "安装失败：" + (e && e.message ? e.message : String(e));
    } finally {
      btn.disabled = false;
    }
  }

  async function loadSkills() {
    const box = $("#skills");
    const summary = $("#skills-summary");
    const hostKind = currentHostKind();
    const hostNode = $("#skills-host");
    if (hostNode) hostNode.textContent = hostLabel(hostKind);
    box.innerHTML = "";
    try {
      const res = await C.call("skill/catalog", { host_kind: hostKind });
      const list = res.skills || [];
      const enabledCount = list.filter((s) => s.source === "local").length;
      summary.textContent = list.length
        ? "当前宿主适用技能 " + list.length + " 个，已启用 " + enabledCount + " 个（已启用技能自动加入对话上下文）"
        : "";
      list.forEach((s) => {
        const card = el("div", "skill");
        const enabled = s.source === "local";
        const title = s.display_name || s.name;
        const head = el("div", "skill-head");
        head.appendChild(el("strong", null, title));
        head.appendChild(el("span", "tag " + (enabled ? "on" : "off"), enabled ? "● 已启用" : "○ 已停用"));
        const terms = (s.terminals || []).map(terminalLabel);
        head.appendChild(el("span", "tag", terms.length ? "适用：" + terms.join("、") : "通用"));
        card.appendChild(head);
        card.appendChild(el("div", "muted", s.summary || s.description));
        card.appendChild(el("div", "muted skill-state-line",
          enabled ? "状态：已启用，会自动加载到当前对话上下文" : "状态：已停用，不会加载到对话上下文"));
        const actions = el("div", "skill-actions");
        const toggle = el("button", enabled ? "ghost" : "primary", enabled ? "停用" : "启用");
        const msg = $("#skill-upload-msg");
        toggle.onclick = async () => {
          toggle.disabled = true;
          try {
            await C.call("skill/toggle", { name: s.name, enabled: !enabled });
            if (msg) {
              msg.className = "muted ok-text";
              msg.textContent = enabled
                ? "已停用技能：" + title + "（不再加载到对话上下文）"
                : "已启用技能：" + title + "（会自动加载到当前宿主对话上下文）";
            }
            await loadSkills();
          } catch (e) {
            toggle.disabled = false;
            if (msg) {
              msg.className = "muted bad-text";
              msg.textContent = "操作失败：" + (e && e.message ? e.message : String(e));
            }
          }
        };
        actions.appendChild(toggle);
        const del = el("button", "ghost danger", "删除");
        del.onclick = async () => {
          if (!confirm("删除技能 " + title + "？")) return;
          await C.call("skill/delete", { name: s.name });
          await loadSkills();
        };
        actions.appendChild(del);
        card.appendChild(actions);
        box.appendChild(card);
      });
      if (!list.length) {
        box.appendChild(el("div", "muted",
          "当前宿主（" + hostLabel(hostKind) + "）还没有适用的技能。可上传 .md 或 .zip 技能文件安装。"));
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
    $("#skill-upload-btn").onclick = uploadSkill;
    $("#skill-file").onchange = () => {
      const msg = $("#skill-upload-msg");
      const f = $("#skill-file").files && $("#skill-file").files[0];
      msg.className = "muted";
      msg.textContent = f ? "已选择：" + f.name + "，点击“上传安装”" : "支持上传 SKILL.md 文件，或包含 SKILL.md 的 .zip 技能包。";
    };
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