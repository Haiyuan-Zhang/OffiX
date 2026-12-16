---
name: wps-spreadsheet-helper
description: 面向 WPS 表格 / Excel 工作簿的数据读取、计算与格式处理助手。需要读取区域、写入单元格、设置公式或格式时，先查本技能的写法，避免写出跑不起来的 JSA。
required-tools: [host_jsa_exec, doc_read, propose_action_plan]
terminals: [excel]
display_name: 表格数据助手
summary: 在 WPS/Excel 里读写当前工作表：汇总数据、公式计算、查找替换、区域格式与表格整理。
---

# wps-spreadsheet-helper

本技能适用于**表格工作簿**（WPS 表格 / Excel）。当前宿主是文字或演示时不要套用本文写法。

## 执行模型

`host_jsa_exec` 的代码作为一个函数体执行，作用域内可用：

- `Application`：WPS 全局对象。
- `doc`：当前工作簿（`ActiveWorkbook`）。
- `console`：日志会被捕获并回传。

用 `return` 返回可 JSON 序列化的值。代码必须使用 **ES5** 语法（`var`、`function`，不要箭头函数、模板字符串、`let/const`）。


## WPS JSA 兼容性要点（务必遵守）

- **整块读取，禁止逐格循环**：用 `ws.Range("D2:D261").Value2` 一次取回二维数组，再在 JS 内处理。不要写循环去访问 `Range("D" + i).Text`、`.Cells.Item(r,c).Value2`、`NumberFormat`，哪怕只有 200 多行也会因宿主往返次数过多而超过 60 秒超时。
- **多格区域的 `.Text` 不要当二维数组**：`Range("D1:D261").Text` 在 WPS JSA 中可能返回 `null`，`text[i][0]` 会报 `Cannot read properties of null`。需要显示文本时，用 `Value2` 读取值、用 `Range(...).NumberFormat`（单格或整列一次读取，若返回异常则跳过），日期判断直接在 JS 里按字符串解析。
- **`.Cells` 是集合**：使用 `ws.Cells.Item(r, c)`，不要写成 `ws.Cells(r, c)`（会报 `ws.Cells is not a function`）。
- **`.Address()` 可能不可靠**：WPS 中 `UsedRange.Address()` 可能返回函数源码字符串；用 `ur.Row / ur.Column / ur.Rows.Count / ur.Columns.Count` 自行拼地址。
- **日期列常是文本**（`NumberFormat = "@"`）：`Value2` 返回 `"2021-1-7"`、`"2021-11-"` 这类字符串，直接按字符串规则补全并在方案中写回文本或日期值。
- **报错或超时后不要原样重试**：缩小到精确列范围一次读取，脚本内完成解析并只返回精简结果（如 `{total, changed, samples}`）。

## 常用片段

获取当前工作表与已用区域：

```js
var sheet = doc.ActiveSheet;
var used = sheet.UsedRange;
return {
  sheet: sheet.Name,
  address: used.Address(),
  rows: used.Rows.Count,
  cols: used.Columns.Count
};
```

读取区域二维数组（注意：`.Cells` 是集合，使用 `.Cells.Item(r, c)`，不要写成 `.Cells(r, c)`）：

```js
var sheet = doc.ActiveSheet;
var lastRow = sheet.UsedRange.Rows.Count;
var out = [];
var limit = Math.min(lastRow, 200);
for (var r = 1; r <= limit; r++) {
  var row = [];
  for (var c = 1; c <= 5; c++) {
    row.push(sheet.Cells.Item(r, c).Value2);
  }
  out.push(row);
}
return out;
```

读取单个区域与写入值：

```js
var sheet = doc.ActiveSheet;
return { name: sheet.Name, a1: sheet.Range("A1").Value2 };
```

写入单元格或区域：

```js
var sheet = doc.ActiveSheet;
sheet.Range("D2").Value2 = 123;
sheet.Range("D2").Formula = "=SUM(B2:B10)";
return { ok: true };
```

设置格式：

```js
var range = doc.ActiveSheet.Range("A1:C1");
range.Font.Bold = true;
range.NumberFormat = "0.00";
return { ok: true };
```

## 规则

1. 只读优先：先读数据再计算；写回使用 `propose_action_plan`（`set-range-values`、`set-formula`、`set-cell-format`）或用户明确确认的 `host_jsa_exec`。
2. 读取整列/整表前先通过 `UsedRange` 限制范围，避免脚本卡住宿主。
3. 读取失败时返回原始错误信息（用 try/catch 包住并返回 `String(e)`），便于定位 WPS 版本差异。
4. 不要操作未打开的工作簿；不要执行宏、Shell 或外部程序。
