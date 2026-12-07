// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use crate::swc_util::MemberObjects;
use crate::tags::Tags;
use deno_ast::oxc::ast::ast::{
  ArrowFunctionExpression, ComputedMemberExpression, Expression, Function,
  PrivateFieldExpression, Program, StaticMemberExpression,
};

#[derive(Debug)]
pub struct NoSyncFnInAsyncFn;

const CODE: &str = "no-sync-fn-in-async-fn";
const MESSAGE: &str =
  "Sync fn is used inside an async fn, this blocks deno event loop";

impl LintRule for NoSyncFnInAsyncFn {
  fn tags(&self) -> Tags {
    &[]
  }

  fn code(&self) -> &'static str {
    CODE
  }

  fn lint_program_with_ast_view<'a>(
    &self,
    context: &mut Context<'a>,
    program: &Program<'a>,
  ) {
    let mut handler = NoSyncFnInAsyncFnHandler::default();
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

/// Extracts a property name from a static member expression property.
fn extract_static_prop_name<'a>(
  member: &'a StaticMemberExpression<'a>,
) -> Option<&'a str> {
  Some(member.property.name.as_str())
}

/// Extracts a property name from a computed member expression.
fn extract_computed_prop_name<'a>(
  member: &'a ComputedMemberExpression<'a>,
) -> Option<&'a str> {
  match &member.expression {
    Expression::StringLiteral(s) => s.value.as_str(),
    Expression::Identifier(ident) => Some(ident.name.as_str()),
    Expression::TemplateLiteral(tpl)
      if tpl.expressions.is_empty() && tpl.quasis.len() == 1 =>
    {
      Some(tpl.quasis[0].value.raw.as_str())
    }
    _ => None,
  }
}

fn check_deno_sync_call(
  obj: &Expression,
  prop_symbol: Option<&str>,
  span: deno_ast::oxc::span::Span,
  inside_async_fn: bool,
  ctx: &mut Context,
) {
  if !inside_async_fn {
    return;
  }

  if let Expression::Identifier(ident) = obj {
    if ident.name.as_str() != "Deno" {
      return;
    }

    if let Some(prop) = prop_symbol {
      if let Some(async_name) = prop.strip_suffix("Sync") {
        ctx.add_diagnostic_with_hint(
          span,
          CODE,
          MESSAGE,
          format!(
            "Consider changing this to an async equivalent: `await Deno.{}(..)`",
            async_name
          ),
        );
      }
    }
  }
}

#[derive(Default)]
struct NoSyncFnInAsyncFnHandler {
  /// Whether each enclosing function is async, innermost last. Only the
  /// innermost function matters: a sync callback inside an async function
  /// does not block the async one.
  fn_stack: Vec<bool>,
  member_objects: MemberObjects,
}

impl NoSyncFnInAsyncFnHandler {
  fn inside_async_fn(&self) -> bool {
    self.fn_stack.last().copied().unwrap_or(false)
  }
}

impl Handler<'_> for NoSyncFnInAsyncFnHandler {
  fn function(&mut self, n: &Function, _ctx: &mut Context) {
    self.fn_stack.push(n.r#async);
  }

  fn function_exit(&mut self, _n: &Function, _ctx: &mut Context) {
    self.fn_stack.pop();
  }

  fn arrow_function_expression(
    &mut self,
    n: &ArrowFunctionExpression,
    _ctx: &mut Context,
  ) {
    self.fn_stack.push(n.r#async);
  }

  fn arrow_function_expression_exit(
    &mut self,
    _n: &ArrowFunctionExpression,
    _ctx: &mut Context,
  ) {
    self.fn_stack.pop();
  }

  fn static_member_expression(
    &mut self,
    member: &StaticMemberExpression,
    ctx: &mut Context,
  ) {
    // Not check chained member expressions (e.g. `foo.bar.baz`)
    self.member_objects.visit(&member.object);
    if self.member_objects.is_object_of_member(member.span) {
      return;
    }

    let prop = extract_static_prop_name(member);
    check_deno_sync_call(
      &member.object,
      prop,
      member.span,
      self.inside_async_fn(),
      ctx,
    );
  }

  fn computed_member_expression(
    &mut self,
    member: &ComputedMemberExpression,
    ctx: &mut Context,
  ) {
    self.member_objects.visit(&member.object);
    if self.member_objects.is_object_of_member(member.span) {
      return;
    }

    let prop = extract_computed_prop_name(member);
    check_deno_sync_call(
      &member.object,
      prop,
      member.span,
      self.inside_async_fn(),
      ctx,
    );
  }

  fn private_field_expression(
    &mut self,
    member: &PrivateFieldExpression,
    ctx: &mut Context,
  ) {
    self.member_objects.visit(&member.object);
    if self.member_objects.is_object_of_member(member.span) {
      return;
    }

    let prop = Some(member.field.name.as_str());
    check_deno_sync_call(
      &member.object,
      prop,
      member.span,
      self.inside_async_fn(),
      ctx,
    );
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_sync_fn_in_async_fn_is_valid() {
    assert_lint_ok! {
    NoSyncFnInAsyncFn,
          r#"
      function foo(things) {
        Deno.readTextFileSync("");
      }
      "#,
          r#"
      const foo = (things) => {
        Deno.readTextFileSync("");
      }
      "#,
          r#"
      const foo = function(things) {
        Deno.readTextFileSync("");
      }
      "#,
          r#"
      class Foo {
        foo(things) {
          Deno.readTextFileSync("");
        }
      }
      "#,
          r#"
      async function foo() {
        const read = (path) => Deno.readTextFileSync(path);
        [].map(function (path) {
          return Deno.readTextFileSync(path);
        });
      }
      "#,
        }
  }

  #[test]
  fn no_sync_fn_in_async_fn_is_invalid() {
    assert_lint_err! {
      NoSyncFnInAsyncFn,
      MESSAGE,
      "Consider changing this to an async equivalent: `await Deno.readTextFile(..)`",
      r#"
      async function foo(things) {
        Deno.readTextFileSync("");
      }
      "#: [{ line: 3, col: 8 }],
      r#"
      const foo = async (things) => {
        Deno.readTextFileSync("");
      }
      "#: [{ line: 3, col: 8 }],
      r#"
      const foo = async function (things) {
        Deno.readTextFileSync("");
      }
      "#: [{ line: 3, col: 8 }],
      r#"
      class Foo {
        async foo(things) {
          Deno.readTextFileSync("");
        }
      }
      "#: [{ line: 4, col: 10 }],
      r#"
      function foo() {
        return async () => Deno.readTextFileSync("");
      }
      "#: [{ line: 3, col: 27 }],
    }
  }
}
