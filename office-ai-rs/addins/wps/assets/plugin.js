/* WPS ribbon entry: opens the task pane, no login step. */
(function (global) {
  "use strict";
  var SIDEBAR = "/officeai-wps/pages/sidebar/index.html";
  var pane = null;

  function openPane() {
    if (typeof wps === "undefined" || !wps.CreateTaskPane) {
      window.open(SIDEBAR, "_blank", "width=460,height=760");
      return;
    }
    if (!pane) pane = wps.CreateTaskPane(SIDEBAR);
    pane.Visible = true;
  }

  function reportStatus() {
    var node = document.getElementById("status");
    if (!node) return;
    if (typeof wps === "undefined") {
      node.textContent = "未检测到 WPS 对象模型，将以独立窗口打开。";
    } else if (wps.CreateTaskPane) {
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
      if (id === "btnSession") openPane();
      else if (id === "btnSetting") { openPane(); }
      else if (id === "btnDiagnosticLog") {
        if (typeof wps !== "undefined" && wps.CreateTaskPane) {
          if (!pane) pane = wps.CreateTaskPane(SIDEBAR);
          pane.Visible = true;
        } else {
          window.open(SIDEBAR, "_blank");
        }
      }
      return true;
    },
    GetImage: function () { return "images/icon.svg"; },
    GetTabLabel: function () { return "Office AI"; },
    GetLabel: function () { return "打开助手"; },
    OnGetLabel: function () { return "示例文档"; },
  };
  global.ribbon = ribbon;

  if (document.readyState !== "loading") reportStatus();
  else document.addEventListener("DOMContentLoaded", reportStatus);
})(window);