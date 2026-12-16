/* WPS ribbon entry: opens the task pane, no login step. */
(function (global) {
  "use strict";
  var pane = null;

  function hostKindFromPage() {
    var path = "";
    try { path = String(global.location.pathname || ""); } catch (e) {}
    if (path.indexOf("/plugin-et/") >= 0) return "wps-spreadsheet";
    if (path.indexOf("/plugin-wpp/") >= 0) return "wps-presentation";
    if (path.indexOf("/plugin/") >= 0) return "wps-writer";
    return "";
  }

  function sidebarUrl() {
    var origin = "";
    try { origin = global.location.origin; } catch (e) {}
    if (!origin || origin === "null") {
      origin = global.location.protocol + "//" + global.location.host;
    }
    var kind = hostKindFromPage();
    return origin + "/offix-wps/pages/sidebar/index.html" +
      (kind ? "?host=" + encodeURIComponent(kind) : "");
  }

  function wpsHost() {
    var candidates = [global.Application, global.wps && global.wps.Application, global.wps];
    for (var i = 0; i < candidates.length; i++) {
      var c = candidates[i];
      if (c && typeof c.CreateTaskPane === "function") return c;
    }
    return null;
  }

  function openPane() {
    var url = sidebarUrl();
    var host = wpsHost();
    if (!host) {
      global.open(url, "_blank", "width=460,height=760");
      return;
    }
    if (!pane) pane = host.CreateTaskPane(url);
    pane.Visible = true;
  }

  function reportStatus() {
    var node = document.getElementById("status");
    if (!node) return;
    if (!global.wps && !global.Application) {
      node.textContent = "未检测到 WPS 对象模型，将以独立窗口打开。";
    } else if (wpsHost()) {
      node.textContent = "WPS 已就绪，可打开右侧面板。";
    } else {
      node.textContent = "当前 WPS 版本不支持任务窗格，将以独立窗口打开。";
    }
  }

  global.openPane = openPane;

  var ribbon = {
    OnAddinLoad: function (ribbonUI) { this.ribbonUI = ribbonUI; return true; },
    OnAction: function (control) {
      var id = control && control.Id ? control.Id : "";
      if (id === "btnSession" || id === "btnSetting" || id === "btnDiagnosticLog") openPane();
      return true;
    },
    GetImage: function (control) {
      var id = control && (control.Id || control.id) ? (control.Id || control.id) : "";
      if (id === "btnSession") return "./images/btn-panel.png";
      if (id === "btnSetting") return "./images/btn-settings.png";
      if (id === "btnDiagnosticLog") return "./images/btn-diagnostic.png";
      return "./images/icon.svg";
    },
    GetTabLabel: function () { return "OffiX"; },
    GetLabel: function () { return "打开助手"; },
    OnGetLabel: function () { return "示例文档"; },
  };
  global.ribbon = ribbon;

  if (document.readyState !== "loading") reportStatus();
  else document.addEventListener("DOMContentLoaded", reportStatus);
})(window);
