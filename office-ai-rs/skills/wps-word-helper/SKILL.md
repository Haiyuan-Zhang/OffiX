---
name: wps-word-helper
description: 面向 WPS 文字 / Word 文档的写作与排版助手。用到选区读写、段落遍历、查找替换、批注、修订时，先查本技能的写法，避免写出跑不起来的 JSA。
required-tools: [host_jsa_exec, doc_read, propose_action_plan]
terminals: [word]
display_name: 文字文档助手
summary: 在 WPS/Word 里读写当前文档：总结、改写、查找替换、批注、修订与表格处理。
---

# wps-word-helper

本技能适用于**文字文档**（WPS 文字 / Word）。当前宿主是表格或演示时不要套用本文写法。

## 执行模型

`host_jsa_exec` 的代码作为一个函数体执行，作用域内可用：

- `Application`：WPS 全局对象。
- `doc`：当前任务文档。
- `console`：日志会被捕获并回传。

用 `return` 返回可 JSON 序列化的值。代码必须使用 **ES5** 语法（`var`、`function`，不要箭头函数、模板字符串、`let/const`）。

## 常用片段

读取选区文字：

```js
return { text: Application.Selection.Text };
```

查找并统计：

```js
var range = doc.Content;
var found = 0;
while (range.Find.Execute("旧词")) { found++; }
return { found: found };
```

替换选区：

```js
Application.Selection.Text = "新内容";
return { ok: true };
```

给选区加批注：

```js
doc.Comments.Add(Application.Selection.Range, "这里是批注内容");
return { ok: true };
```

遍历段落取前 20 段：

```js
var out = [];
for (var i = 1; i <= Math.min(doc.Paragraphs.Count, 20); i++) {
  out.push(doc.Paragraphs.Item(i).Range.Text);
}
return out;
```

## 规则

1. 只读优先：先读再改；任何写入都要通过 `propose_action_plan` 或用户明确确认的 `host_jsa_exec`。
2. 不要操作未打开的文档；不要执行宏、Shell 或外部程序。
3. 大量修改时分批返回进度，避免长脚本卡住宿主。
4. 报错时把原始错误信息一并返回，便于定位版本差异。