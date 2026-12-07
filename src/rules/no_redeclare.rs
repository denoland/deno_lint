// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::tags::{self, Tags};
use deno_ast::oxc::ast::ast::{
  ArrowFunctionExpression, BindingIdentifier, BindingPattern, FormalParameter,
  FormalParameterRest, Function, FunctionType, ObjectProperty, Program,
  PropertyDefinition, PropertyKind, TSType, VariableDeclarator,
};
use deno_ast::oxc::ast_visit::{walk, Visit};
use deno_ast::oxc::syntax::scope::ScopeFlags;
use deno_ast::oxc::syntax::symbol::SymbolId;

use std::collections::HashSet;

#[derive(Debug)]
pub struct NoRedeclare;

const CODE: &str = "no-redeclare";
const MESSAGE: &str = "Redeclaration is not allowed";

impl LintRule for NoRedeclare {
  fn tags(&self) -> Tags {
    &[tags::RECOMMENDED]
  }

  fn code(&self) -> &'static str {
    CODE
  }

  fn lint_program_with_ast_view<'a>(
    &self,
    context: &mut Context<'a>,
    program: &Program<'a>,
  ) {
    let mut visitor = NoRedeclareVisitor {
      context,
      declared: Default::default(),
    };
    visitor.visit_program(program);
  }
}

struct NoRedeclareVisitor<'c, 'a> {
  context: &'c mut Context<'a>,
  /// Symbols that already have a declaration. A redeclaration (`var a; var
  /// a;`, or a duplicate parameter) binds the same symbol again.
  declared: HashSet<SymbolId>,
}

impl NoRedeclareVisitor<'_, '_> {
  fn declare(&mut self, ident: &BindingIdentifier) {
    if let Some(symbol_id) = ident.symbol_id.get() {
      if !self.declared.insert(symbol_id) {
        self.context.add_diagnostic(ident.span, CODE, MESSAGE);
      }
    }
  }

  fn declare_pattern(&mut self, pattern: &BindingPattern) {
    let mut idents = Vec::new();
    collect_binding_idents(pattern, &mut idents);
    for ident in idents {
      self.declare(ident);
    }
  }
}

// This mirrors swc's visitor on main, which only looked at function
// declarations, variable declarators and the parameters of functions
// (not of arrow functions or object setters), and never inside types or
// variable initializers.
impl<'a> Visit<'a> for NoRedeclareVisitor<'_, 'a> {
  fn visit_function(&mut self, f: &Function<'a>, flags: ScopeFlags) {
    if f.body.is_none() {
      return;
    }
    if f.r#type == FunctionType::FunctionDeclaration {
      if let Some(id) = &f.id {
        self.declare(id);
      }
    }
    walk::walk_function(self, f, flags);
  }

  fn visit_formal_parameter(&mut self, param: &FormalParameter<'a>) {
    self.declare_pattern(&param.pattern);
    walk::walk_formal_parameter(self, param);
  }

  fn visit_formal_parameter_rest(&mut self, rest: &FormalParameterRest<'a>) {
    self.declare_pattern(&rest.rest.argument);
    walk::walk_formal_parameter_rest(self, rest);
  }

  fn visit_arrow_function_expression(
    &mut self,
    arrow: &ArrowFunctionExpression<'a>,
  ) {
    // swc's arrow parameters were patterns, not params, so weren't checked.
    walk::walk_arrow_function_body(self, &arrow.body);
  }

  fn visit_object_property(&mut self, prop: &ObjectProperty<'a>) {
    if prop.kind == PropertyKind::Set {
      self.visit_property_key(&prop.key);
      if let deno_ast::oxc::ast::ast::Expression::FunctionExpression(func) =
        &prop.value
      {
        if let Some(body) = &func.body {
          self.visit_function_body(body);
        }
      }
      return;
    }
    walk::walk_object_property(self, prop);
  }

  fn visit_variable_declarator(&mut self, v: &VariableDeclarator<'a>) {
    self.declare_pattern(&v.id);
  }

  fn visit_property_definition(&mut self, p: &PropertyDefinition<'a>) {
    if let Some(expr) = p.key.as_expression() {
      self.visit_expression(expr);
    }

    if let Some(value) = &p.value {
      self.visit_expression(value);
    }
  }

  fn visit_ts_type(&mut self, _ty: &TSType<'a>) {}
}

fn collect_binding_idents<'b, 'a>(
  pattern: &'b BindingPattern<'a>,
  out: &mut Vec<&'b BindingIdentifier<'a>>,
) {
  match pattern {
    BindingPattern::BindingIdentifier(ident) => out.push(ident),
    BindingPattern::ObjectPattern(obj) => {
      for prop in &obj.properties {
        collect_binding_idents(&prop.value, out);
      }
      if let Some(rest) = &obj.rest {
        collect_binding_idents(&rest.argument, out);
      }
    }
    BindingPattern::ArrayPattern(arr) => {
      for elem in arr.elements.iter().flatten() {
        collect_binding_idents(elem, out);
      }
      if let Some(rest) = &arr.rest {
        collect_binding_idents(&rest.argument, out);
      }
    }
    BindingPattern::AssignmentPattern(assign) => {
      collect_binding_idents(&assign.left, out);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_redeclare_valid() {
    assert_lint_ok! {
      NoRedeclare,
      // swc didn't check arrow function parameters or variable initializers
      "const f = (a, a) => {};",
      // separate namespaces with the same name have separate scopes
      "namespace N { export const a = 1; } namespace N { export const a = 2; }",
      "var a = 3; var b = function() { var a = 10; };",
      "var a = 3; a = 10;",
      "if (true) {\n    let b = 2;\n} else {    \nlet b = 3;\n}",
      "class C {
        constructor(a: string) {}
      }
      class D {
        constructor(a: string) {}
      }",

      // https://github.com/denoland/deno_lint/issues/615
      "class T { #foo(x) {} #bar(x) {} }",
      r#"
      async function test(t) {
        await t.step("one", async () => {
          const err = await assertRejects(() => foo());
        });
        await t.step("two", async () => {
          const err = await assertRejects(() => bar());
        });
      }
      "#,
      r#"
      async function build(config) {
        const env = {};
        for (const key of Object.keys(env)) {
          delete env[key];
        }
        if (config.cacheConfig !== undefined) {
          if (cache) {
            const key = new URL("https://example.com/" + config.cacheConfig.key);
            await cache.match(key);
          }
        }
      }
      "#,
      r#"
      async function* runWithPipedLogs(result) {
        while (stdoutRead || stderrRead) {
          const { result, level } = await Promise.race([
            stdoutRead,
            stderrRead,
          ]);
          yield {
            level,
            message: result.value,
          };
        }
      }
      "#,
    };
  }

  #[test]
  fn no_redeclare_invalid() {
    assert_lint_err! {
      NoRedeclare,
      "var a = 3; var a = 10;": [{col: 15, message: MESSAGE}],
      // duplicate parameters are reported once
      "function f(a, a) {}": [{col: 14, message: MESSAGE}],
      "function f(a, ...a) {}": [{col: 17, message: MESSAGE}],
      "switch(foo) { case a: var b = 3;\ncase b: var b = 4}": [{col: 12, line: 2, message: MESSAGE}],
      "var a = 3; var a = 10;": [{col: 15, message: MESSAGE}],
      "var a = {}; var a = [];": [{col: 16, message: MESSAGE}],
      "var a; function a() {}": [{col: 16, message: MESSAGE}],
      "function a() {} function a() {}": [{col: 25, message: MESSAGE}],
      "var a = function() { }; var a = function() { }": [{col: 28, message: MESSAGE}],
      "var a = function() { }; var a = new Date();": [{col: 28, message: MESSAGE}],
      "var a; var a;": [{col: 11, message: MESSAGE}],
      "export var a; var a;": [{col: 18, message: MESSAGE}],
      "function f() { var a; var a; }": [{col: 26, message: MESSAGE}],
      "function f(a) { var a; }": [{col: 20, message: MESSAGE}],
      "function f() { var a; if (test) { var a; } }": [{col: 38, message: MESSAGE}],
      "for (var a, a;;);": [{col: 12, message: MESSAGE}],
      "let a; let a;": [{col: 11, message: MESSAGE}],
      "let a; const a = 0;": [{col: 13, message: MESSAGE}],
      "const a = 0; const a = 0;": [{col: 19, message: MESSAGE}],
      "if (test) { let a; let a; }": [{col: 23, message: MESSAGE}],
      "switch (test) { case 0: let a; let a; }": [{col: 35, message: MESSAGE}],
      "for (let a, a;;);": [{col: 12, message: MESSAGE}],
      "for (let [a, a] in xs);": [{col: 13, message: MESSAGE}],
      "function f() { let a; let a; }": [{col: 26, message: MESSAGE}],
      "function f(a) { let a; }": [{col: 20, message: MESSAGE}],
      "function f() { if (test) { let a; let a; } }": [{col: 38, message: MESSAGE}],
      "var a = 3; var a = 10; var a = 15;": [{col: 15, message: MESSAGE}, {col: 27, message: MESSAGE}],
      "var a; var {a = 0, b: Object = 0} = {};": [{line: 1, col: 12, message: MESSAGE}],
      "var a; var {a = 0, b: globalThis = 0} = {};": [{line: 1, col: 12, message: MESSAGE}],
      "function f(foo: number, foo: string) {}": [{line: 1, col: 24, message: MESSAGE}],
    }
  }
}
