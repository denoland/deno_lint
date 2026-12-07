// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use deno_ast::oxc::ast::ast::{
  ArrowFunctionExpression, AwaitExpression, Expression, ForOfStatement,
  Function, MethodDefinition, MethodDefinitionKind, ObjectProperty, Program,
  PropertyKind,
};
use deno_ast::oxc::span::Span;
use std::collections::HashSet;

#[derive(Debug)]
pub struct NoTopLevelAwait;

const CODE: &str = "no-top-level-await";
const MESSAGE: &str = "Top level await is not allowed";

impl LintRule for NoTopLevelAwait {
  fn code(&self) -> &'static str {
    CODE
  }

  fn lint_program_with_ast_view<'a>(
    &self,
    context: &mut Context<'a>,
    program: &Program<'a>,
  ) {
    let mut handler = NoTopLevelAwaitHandler::default();
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

#[derive(Default)]
struct NoTopLevelAwaitHandler {
  fn_depth: u32,
  /// Spans of functions that `await` can't be used in directly, and which
  /// so don't stop it from being reported: constructors, object getters and
  /// setters, and non-async object methods.
  non_async_members: HashSet<Span>,
}

impl Handler<'_> for NoTopLevelAwaitHandler {
  fn method_definition(&mut self, n: &MethodDefinition, _ctx: &mut Context) {
    if n.kind == MethodDefinitionKind::Constructor {
      self.non_async_members.insert(n.value.span);
    }
  }

  fn object_property(&mut self, n: &ObjectProperty, _ctx: &mut Context) {
    let Expression::FunctionExpression(func) = &n.value else {
      return;
    };
    let is_non_async_member = match n.kind {
      PropertyKind::Get | PropertyKind::Set => true,
      PropertyKind::Init => n.method && !func.r#async,
    };
    if is_non_async_member {
      self.non_async_members.insert(func.span);
    }
  }

  fn function(&mut self, n: &Function, _ctx: &mut Context) {
    if !self.non_async_members.contains(&n.span) {
      self.fn_depth += 1;
    }
  }

  fn function_exit(&mut self, n: &Function, _ctx: &mut Context) {
    if !self.non_async_members.contains(&n.span) {
      self.fn_depth -= 1;
    }
  }

  fn arrow_function_expression(
    &mut self,
    _n: &ArrowFunctionExpression,
    _ctx: &mut Context,
  ) {
    self.fn_depth += 1;
  }

  fn arrow_function_expression_exit(
    &mut self,
    _n: &ArrowFunctionExpression,
    _ctx: &mut Context,
  ) {
    self.fn_depth -= 1;
  }

  fn await_expression(
    &mut self,
    await_expr: &AwaitExpression,
    ctx: &mut Context,
  ) {
    if self.fn_depth == 0 {
      ctx.add_diagnostic(await_expr.span, CODE, MESSAGE);
    }
  }

  fn for_of_statement(
    &mut self,
    for_of_stmt: &ForOfStatement,
    ctx: &mut Context,
  ) {
    if for_of_stmt.r#await && self.fn_depth == 0 {
      ctx.add_diagnostic(for_of_stmt.span, CODE, MESSAGE);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_top_level_await_valid() {
    assert_lint_ok! {
      NoTopLevelAwait,
      r#"const o = { async m() { await foo(); } };"#,
      r#"function f() { const o = { m() { await foo(); } }; }"#,
      r#"async function foo() { await bar(); }"#,
      r#"const foo = async function () { await bar()};"#,
      r#"const foo = () => { await bar()};"#,
      r#"async function foo() { for await (item of items){}}"#,
      r#"async function foo() { await bar(); }"#,
      r#"class Foo {
        async foo() { await task(); }
        private async bar(){ await task(); }
      }"#,
      r#"const foo = { bar : async () => { await task()} }"#,
    };
  }

  #[test]
  fn no_top_level_await_invalid() {
    assert_lint_err! {
      NoTopLevelAwait,
      // Constructors, object getters and setters, and non-async object
      // methods can't contain `await`.
      r#"const o = { m() { await foo(); } };"#: [{ col: 18, message: MESSAGE }],
      r#"const o = { get g() { await foo(); } };"#: [{ col: 22, message: MESSAGE }],
      r#"class A { constructor() { await foo(); } }"#: [{ col: 26, message: MESSAGE }],
      r#"await foo()"#: [
        {
          col: 0,
          message: MESSAGE,
        },
      ],
      r#"for await (item of items) {}"#: [
        {
          col: 0,
          message: MESSAGE,
        },
      ],
    };
  }
}
