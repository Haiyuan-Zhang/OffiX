/* WPS JS add-in host adapter: selection, document context and action-plan apply. */
(function (global) {
  "use strict";

  function kindFromQuery() {
    try {
      const host = new URLSearchParams(global.location.search).get("host") || "";
      if (host === "wps-writer" || host === "wps-spreadsheet" || host === "wps-presentation") {
        return host;
      }
    } catch (e) { /* ignore */ }
    return "";
  }

  function detectKind() {
    const fromQuery = kindFromQuery();
    if (fromQuery) return fromQuery;
    try {
      if (typeof wps === "undefined") return "unknown";
      if (wps.WpsApplication) {
        const app = wps.WpsApplication();
        if (app && app.ActiveWorkbook) return "wps-spreadsheet";
        if (app && app.ActivePresentation) return "wps-presentation";
        if (app && app.ActiveDocument) return "wps-writer";
      }
      if (wps.EtApplication) return "wps-spreadsheet";
      if (wps.WppApplication) return "wps-presentation";
    } catch (e) { /* fall through */ }
    return "wps-writer";
  }

  function appFor(kind) {
    if (typeof wps === "undefined") return null;
    try {
      if (kind.indexOf("spreadsheet") >= 0 && wps.EtApplication) return wps.EtApplication();
      if (kind.indexOf("presentation") >= 0 && wps.WppApplication) return wps.WppApplication();
      if (wps.WpsApplication) return wps.WpsApplication();
    } catch (e) { return null; }
    return null;
  }

  const Host = {
    kind: detectKind(),
    capabilities: {
      readSelection: true,
      replaceSelection: true,
      insertText: true,
      writeRanges: true,
      writeSlideText: true,
      writeSpeakerNotes: true,
      comments: true,
      trackedChanges: true,
    },

    app() { return appFor(this.kind); },

    async getContext() {
      const ctx = { host_kind: this.kind, capabilities: this.capabilities };
      const app = this.app();
      if (!app) return ctx;
      try {
        if (this.kind === "wps-spreadsheet") {
          const sheet = app.ActiveSheet;
          ctx.active_sheet = sheet && sheet.Name;
          const wb = app.ActiveWorkbook;
          ctx.document_name = wb && wb.Name;
          try {
            const sheets = wb.Worksheets;
            const names = [];
            for (let i = 1; i <= sheets.Count; i++) names.push(String(sheets.Item(i).Name));
            ctx.sheet_names = names;
          } catch (e) { /* ignore */ }
          try {
            const ur = sheet.UsedRange;
            ctx.used_range = {
              row: Number(ur.Row),
              column: Number(ur.Column),
              rows: Number(ur.Rows.Count),
              columns: Number(ur.Columns.Count),
            };
          } catch (e) { /* ignore */ }
          try {
            const sel = app.Selection;
            if (sel) {
              try {
                ctx.selection_address = sel.Address();
              } catch (e) { /* ignore */ }
              const v = sel.Value2;
              ctx.selection_text = Array.isArray(v) ? JSON.stringify(v) : String(v == null ? "" : v);
            }
          } catch (e) { /* ignore */ }
        } else if (this.kind === "wps-presentation") {
          const pres = app.ActivePresentation;
          ctx.document_name = pres && pres.Name;
          ctx.slide_index = app.ActiveWindow && app.ActiveWindow.View
            ? app.ActiveWindow.View.Slide.SlideIndex - 1 : 0;
          const shapes = this._selectedShapes();
          ctx.selection_text = shapes.map((s) => this._shapeText(s)).join("\n");
        } else {
          const doc = app.ActiveDocument;
          ctx.document_name = doc && doc.Name;
          ctx.document_path = doc && doc.FullName;
          const sel = app.Selection;
          ctx.selection_text = sel ? String(sel.Text || "") : "";
        }
      } catch (e) {
        ctx.warning = String(e);
      }
      return ctx;
    },

    _selectedShapes() {
      try {
        const app = this.app();
        const slide = app.ActiveWindow.View.Slide;
        const out = [];
        const count = slide.Shapes.Count;
        for (let i = 1; i <= count; i++) out.push(slide.Shapes.Item(i));
        return out;
      } catch (e) { return []; }
    },

    _shapeText(shape) {
      try {
        if (shape.HasTextFrame && shape.TextFrame.HasText) return String(shape.TextFrame.TextRange.Text || "");
      } catch (e) { /* ignore */ }
      return "";
    },

    async applyPlan(plan) {
      const result = { plan_id: plan.plan_id || "", applied: true, applied_operations: 0, errors: [] };
      const app = this.app();
      if (!app) throw new Error("当前没有检测到 WPS 宿主");
      for (const op of plan.operations || []) {
        try {
          this._applyOne(app, op);
          result.applied_operations++;
        } catch (e) {
          result.applied = false;
          result.errors.push(op.type + ": " + String(e));
        }
      }
      return result;
    },

    _applyOne(app, op) {
      if (op.type === "replace-text") {
        const sel = app.Selection;
        if (!sel) throw new Error("没有选区");
        sel.Text = op.replacement == null ? "" : String(op.replacement);
      } else if (op.type === "insert-text") {
        const sel = app.Selection;
        if (!sel) throw new Error("没有选区");
        if (sel.InsertAfter) sel.InsertAfter(String(op.text || ""));
        else sel.Text = String(sel.Text || "") + String(op.text || "");
      } else if (op.type === "set-range-values") {
        const sheet = this._sheet(app, op.sheet);
        sheet.Range(op.address).Value2 = op.values;
      } else if (op.type === "set-formula") {
        const sheet = this._sheet(app, op.sheet);
        sheet.Range(op.address).Formula = op.formula;
      } else if (op.type === "set-cell-format") {
        const sheet = this._sheet(app, op.sheet);
        const range = sheet.Range(op.address);
        const fmt = op.format || {};
        if (fmt.bold != null) range.Font.Bold = !!fmt.bold;
        if (fmt.italic != null) range.Font.Italic = !!fmt.italic;
        if (fmt.font_size != null) range.Font.Size = Number(fmt.font_size);
        if (fmt.number_format) range.NumberFormat = fmt.number_format;
      } else if (op.type === "set-slide-text") {
        const slide = app.ActivePresentation.Slides.Item((op.slide_index || 0) + 1);
        const shape = this._findShape(slide, op.shape_id);
        if (!shape) throw new Error("找不到文本框 " + op.shape_id);
        shape.TextFrame.TextRange.Text = String(op.text || "");
      } else if (op.type === "set-speaker-notes") {
        const slide = app.ActivePresentation.Slides.Item((op.slide_index || 0) + 1);
        if (slide.NotesPage && slide.NotesPage.Shapes.Count > 0) {
          const body = slide.NotesPage.Shapes.Item(2);
          body.TextFrame.TextRange.Text = String(op.text || "");
        } else {
          throw new Error("该幻灯片没有备注页");
        }
      } else {
        throw new Error("不支持的操作类型 " + op.type);
      }
    },

    _sheet(app, name) {
      if (!name) return app.ActiveSheet;
      return app.ActiveWorkbook.Worksheets.Item(name);
    },

    _findShape(slide, shapeId) {
      const count = slide.Shapes.Count;
      for (let i = 1; i <= count; i++) {
        const shape = slide.Shapes.Item(i);
        if (String(shape.Name) === String(shapeId) || String(i) === String(shapeId)) return shape;
      }
      return null;
    },

    /** Execute a JSA snippet for the `host_jsa_exec` tool. */
    async execScript(code) {
      const app = this.app();
      const logs = [];
      const sandboxConsole = {
        log: (...args) => logs.push(args.map((a) => safeString(a)).join(" ")),
        error: (...args) => logs.push("ERROR " + args.map((a) => safeString(a)).join(" ")),
      };
      const doc = this.kind === "wps-spreadsheet"
        ? (app && app.ActiveWorkbook)
        : this.kind === "wps-presentation"
          ? (app && app.ActivePresentation)
          : (app && app.ActiveDocument);
      let value;
      try {
        const fn = new Function("Application", "doc", "console", code);
        value = fn(app, doc, sandboxConsole);
      } catch (e) {
        return { ok: false, output: "脚本错误：" + String(e) + (logs.length ? "\n" + logs.join("\n") : "") };
      }
      let serialized;
      try { serialized = JSON.stringify(value); } catch (e) { serialized = safeString(value); }
      return { ok: true, output: (serialized == null ? "null" : serialized) + (logs.length ? "\n[console]\n" + logs.join("\n") : "") };
    },
  };

  function safeString(v) {
    try { return typeof v === "string" ? v : JSON.stringify(v); } catch (e) { return String(v); }
  }

  global.OffiXHost = Host;
})(window);