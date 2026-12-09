; Rust's outline: functions, impls, structs, cells. @item spans the symbol, @context is its
; kind, @name its name; @cell a `// %%` line.
(function_item "fn" @context name: (identifier) @name) @item
(impl_item "impl" @context type: (_) @name) @item
(struct_item "struct" @context name: (type_identifier) @name) @item
((line_comment) @cell (#match? @cell "^// %%"))
