; Python's outline: functions, classes, cells. @item spans the symbol, @context is its kind,
; @name its name; @cell a `# %%` line.
(function_definition "def" @context name: (identifier) @name) @item
(class_definition "class" @context name: (identifier) @name) @item
((comment) @cell (#match? @cell "^# %%"))
