/* Microsoft Office host adapter (Office.js). Mirrors the WPS adapter interface. */
(function (global) {
  "use strict";

  function hostName() {
    try {
      const h = Office.context.host;
      if (h === Office.HostType.Word) return "ms-word";
      if (h === Office.HostType.Excel) return "ms-excel";
      if (h === Office.HostType.PowerPoint) return "ms-powerpoint";
    } catch (e) { /* not office */ }
    return "unknown";
  }

  function ready() {
    return new Promise((resolve) => {
      if (typeof Office === "undefined") return resolve(false);
      if (Office.onReady) {
        Office.onReady(() => resolve(true));
        setTimeout(() => resolve(true), 1500);
      } else {
        resolve(true);
      }
    });
  }

  const Host = {
    kind: "unknown",
    capabilities: {
      readSelection: true,
      replaceSelection: true,
      insertText: true,
      writeRanges: true,
      writeSlideText: true,
      writeSpeakerNotes: true,
    },

    async init() {
      await ready();
      this.kind = hostName();
      return this.kind;
    },

    async getContext() {
      const ctx = { host_kind: this.kind, capabilities: this.capabilities };
      if (typeof Office === "undefined") return ctx;
      try {
        if (this.kind === "ms-word") {
          await Word.run(async (context) => {
            const selection = context.document.getSelection();
            selection.load("text");
            const body = context.document.body;
            body.load("text");
            await context.sync();
            ctx.selection_text = selection.text || "";
            ctx.document_name = context.document.getFileProperties
              ? (context.document.properties.title || "")
              : "";
            ctx.document_text_length = (body.text || "").length;
          });
        } else if (this.kind === "ms-excel") {
          await Excel.run(async (context) => {
            const sheet = context.workbook.worksheets.getActiveWorksheet();
            const range = context.workbook.getSelectedRange();
            range.load(["address", "values"]);
            sheet.load("name");
            await context.sync();
            ctx.active_sheet = sheet.name;
            ctx.selection_address = range.address;
            ctx.selection_text = JSON.stringify(range.values);
          });
        } else if (this.kind === "ms-powerpoint") {
          ctx.slide_index = 0;
        }
      } catch (e) {
        ctx.warning = String(e);
      }
      return ctx;
    },

    async applyPlan(plan) {
      const result = { plan_id: plan.plan_id || "", applied: true, applied_operations: 0, errors: [] };
      for (const op of plan.operations || []) {
        try {
          await this._applyOne(op);
          result.applied_operations++;
        } catch (e) {
          result.applied = false;
          result.errors.push(op.type + ": " + String(e));
        }
      }
      return result;
    },

    async _applyOne(op) {
      if (this.kind === "ms-word") {
        if (op.type === "replace-text" || op.type === "insert-text") {
          await Word.run(async (context) => {
            const selection = context.document.getSelection();
            if (op.type === "replace-text") selection.insertText(String(op.replacement || ""), "Replace");
            else selection.insertText(String(op.text || ""), "After");
            await context.sync();
          });
          return;
        }
      }
      if (this.kind === "ms-excel") {
        await Excel.run(async (context) => {
          let sheet = context.workbook.worksheets.getActiveWorksheet();
          if (op.sheet) {
            try { sheet = context.workbook.worksheets.getItem(op.sheet); } catch (e) { /* keep active */ }
          }
          const range = sheet.getRange(op.address);
          if (op.type === "set-range-values") range.values = op.values;
          else if (op.type === "set-formula") range.formulas = [[op.formula]];
          else if (op.type === "set-cell-format") {
            const fmt = op.format || {};
            if (fmt.bold != null) range.format.font.bold = !!fmt.bold;
            if (fmt.italic != null) range.format.font.italic = !!fmt.italic;
            if (fmt.font_size != null) range.format.font.size = Number(fmt.font_size);
            if (fmt.number_format) range.numberFormat = [[fmt.number_format]];
          } else throw new Error("unsupported op " + op.type);
          await context.sync();
        });
        return;
      }
      if (this.kind === "ms-powerpoint") {
        throw new Error("PowerPoint 写回需要 PowerPointApi 1.3+，当前版本请使用 WPS 或文件级处理");
      }
      throw new Error("unsupported operation " + op.type);
    },

    async execScript(code) {
      // Office.js cannot eval arbitrary scripts against the host; expose the
      // narrow, documented operations instead.
      if (/selection|activeDocument/i.test(code) && this.kind === "ms-word") {
        const ctx = await this.getContext();
        return { ok: true, output: JSON.stringify({ selection: ctx.selection_text || "" }) };
      }
      return { ok: false, output: "Office 宿主不支持任意脚本执行，请改用结构化 Action Plan 或 doc_read。" };
    },
  };

  global.OfficeAIHost = Host;
})(window);