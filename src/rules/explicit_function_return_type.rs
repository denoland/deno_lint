// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use deno_ast::oxc::ast::ast::{
  Expression, Function, MethodDefinition, MethodDefinitionKind, ObjectProperty,
  Program, PropertyKind,
};
use deno_ast::oxc::span::Span;
use deno_ast::MediaType;
use derive_more::Display;
use std::collections::HashMap;

#[derive(Debug)]
pub struct ExplicitFunctionReturnType;

const CODE: &str = "explicit-function-return-type";

#[derive(Display)]
enum ExplicitFunctionReturnTypeMessage {
  #[display(fmt = "Missing return type on function")]
  MissingRetType,
}

#[derive(Display)]
enum ExplicitFunctionReturnTypeHint {
  #[display(fmt = "Add a return type to the function signature")]
  AddRetType,
}

impl LintRule for ExplicitFunctionReturnType {
  fn code(&self) -> &'static str {
    CODE
  }

  fn lint_program_with_ast_view<'a>(
    &self,
    context: &mut Context<'a>,
    program: &Program<'a>,
  ) {
    // ignore js(x) files
    if matches!(context.media_type(), MediaType::JavaScript | MediaType::Jsx) {
      return;
    }
    let mut handler = ExplicitFunctionReturnTypeHandler::default();
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

#[derive(Default)]
struct ExplicitFunctionReturnTypeHandler {
  /// Functions that are the value of a class or object member, keyed by
  /// the function's span. `None` means the function must not be reported
  /// (constructors, setters, object getters); `Some(span)` is the range to
  /// report, which, like swc's, covers the whole member.
  member_functions: HashMap<Span, Option<Span>>,
}

impl Handler<'_> for ExplicitFunctionReturnTypeHandler {
  fn method_definition(
    &mut self,
    method_def: &MethodDefinition,
    _ctx: &mut Context,
  ) {
    let report = match method_def.kind {
      MethodDefinitionKind::Set | MethodDefinitionKind::Constructor => None,
      MethodDefinitionKind::Get | MethodDefinitionKind::Method => {
        Some(method_def.span)
      }
    };
    self.member_functions.insert(method_def.value.span, report);
  }

  fn object_property(&mut self, prop: &ObjectProperty, _ctx: &mut Context) {
    let Expression::FunctionExpression(func) = &prop.value else {
      return;
    };
    let report = match prop.kind {
      // swc represents object getters and setters as separate nodes rather
      // than functions, so they were never reported.
      PropertyKind::Get | PropertyKind::Set => None,
      PropertyKind::Init if prop.method => Some(prop.span),
      PropertyKind::Init => return,
    };
    self.member_functions.insert(func.span, report);
  }

  fn function(&mut self, function: &Function, ctx: &mut Context) {
    let span = match self.member_functions.get(&function.span) {
      Some(None) => return,
      Some(Some(span)) => *span,
      None => function.span,
    };

    if function.return_type.is_none() {
      ctx.add_diagnostic_with_hint(
        span,
        CODE,
        ExplicitFunctionReturnTypeMessage::MissingRetType,
        ExplicitFunctionReturnTypeHint::AddRetType,
      );
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn explicit_function_return_type_valid() {
    assert_lint_ok! {
      ExplicitFunctionReturnType,
      // constructors can't have a return type
      "class Test { constructor() {} }",
      // swc didn't represent object getters as functions
      "const obj = { get test() { return 1; } };",
      "function fooTyped(): void { }",
      "const bar = (a: string) => { }",
      "const barTyped = (a: string): Promise<void> => { }",
      "class Test { set test(value: string) {} }",
      "const obj = { set test(value: string) {} };",
    };

    assert_lint_ok! {
      ExplicitFunctionReturnType,
      filename: "file:///foo.js",
      "function foo() { }",
      "const bar = (a) => { }",
      "class Test { set test(value) {} }",
      "const obj = { set test(value) {} };",
    };

    assert_lint_ok! {
      ExplicitFunctionReturnType,
      filename: "file:///foo.jsx",
      "export function Foo(props) {return <div>{props.name}</div>}",
      "export default class Foo { render() { return <div></div>}}"
    };
  }

  #[test]
  fn explicit_function_return_type_invalid() {
    assert_lint_err! {
      ExplicitFunctionReturnType,

      // methods are reported on the whole member, like in swc
      r#"class Test { constructor() {} static method() {} }"#: [
      {
        col: 30,
        message: ExplicitFunctionReturnTypeMessage::MissingRetType,
        hint: ExplicitFunctionReturnTypeHint::AddRetType,
      }],
      r#"const obj = { method() {} };"#: [
      {
        col: 14,
        message: ExplicitFunctionReturnTypeMessage::MissingRetType,
        hint: ExplicitFunctionReturnTypeHint::AddRetType,
      }],
      r#"function foo() { }"#: [
      {
        col: 0,
        message: ExplicitFunctionReturnTypeMessage::MissingRetType,
        hint: ExplicitFunctionReturnTypeHint::AddRetType,
      }],
      r#"
function a() {
  function b() {}
}
      "#: [
      {
        line: 2,
        col: 0,
        message: ExplicitFunctionReturnTypeMessage::MissingRetType,
        hint: ExplicitFunctionReturnTypeHint::AddRetType,
      },
      {
        line: 3,
        col: 2,
        message: ExplicitFunctionReturnTypeMessage::MissingRetType,
        hint: ExplicitFunctionReturnTypeHint::AddRetType,
      },
      ]
    }
  }
}
