// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use crate::tags::{self, Tags};
use deno_ast::oxc::ast::ast::{
  ArrowFunctionExpression, CallExpression, Class, Expression, Function,
  FunctionBody, MethodDefinitionKind, Program, Statement, Super,
  ThisExpression,
};
use deno_ast::oxc::ast_visit::{walk, Visit};
use deno_ast::oxc::span::Span;
use deno_ast::oxc::syntax::scope::ScopeFlags;

#[derive(Debug)]
pub struct NoThisBeforeSuper;

const CODE: &str = "no-this-before-super";
const MESSAGE: &str = "In the constructor of derived classes, `this` / `super` are not allowed before calling to `super()`.";
const HINT: &str = "Call `super()` before using `this` or `super` keyword.";

impl LintRule for NoThisBeforeSuper {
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
    let mut handler = NoThisBeforeSuperHandler {
      is_derived_class: Vec::new(),
    };
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

struct NoThisBeforeSuperHandler {
  is_derived_class: Vec<bool>,
}

impl NoThisBeforeSuperHandler {
  fn inside_derived_class(&self) -> bool {
    self.is_derived_class.last().copied().unwrap_or(false)
  }
}

enum FirstAppeared {
  SuperCalled,
  SuperAccessed(Span),
  ThisAccessed(Span),
}

fn check_stmt_for_this_before_super(stmt: &Statement) -> Option<FirstAppeared> {
  let mut checker = SuperCallChecker { result: None };
  checker.visit_statement(stmt);
  checker.result
}

/// Finds whether `this`, `super` or a `super()` call comes first in a
/// statement, skipping nested functions.
struct SuperCallChecker {
  result: Option<FirstAppeared>,
}

impl SuperCallChecker {
  fn record(&mut self, appeared: FirstAppeared) {
    if self.result.is_none() {
      self.result = Some(appeared);
    }
  }
}

impl<'a> Visit<'a> for SuperCallChecker {
  fn visit_this_expression(&mut self, this: &ThisExpression) {
    self.record(FirstAppeared::ThisAccessed(this.span));
  }

  fn visit_super(&mut self, super_: &Super) {
    self.record(FirstAppeared::SuperAccessed(super_.span));
  }

  fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
    // arguments are evaluated before the callee
    self.visit_arguments(&call.arguments);
    if matches!(&call.callee, Expression::Super(_)) {
      self.record(FirstAppeared::SuperCalled);
    }
    walk::walk_call_expression(self, call);
  }

  // `this` and `super` inside nested functions are not checked.
  fn visit_function(&mut self, _func: &Function<'a>, _flags: ScopeFlags) {}

  fn visit_arrow_function_expression(
    &mut self,
    _arrow: &ArrowFunctionExpression<'a>,
  ) {
  }
}

fn check_constructor_body(body: &FunctionBody, ctx: &mut Context) {
  for stmt in &body.statements {
    match check_stmt_for_this_before_super(stmt) {
      None => continue,
      Some(FirstAppeared::SuperCalled) => break,
      Some(FirstAppeared::ThisAccessed(span))
      | Some(FirstAppeared::SuperAccessed(span)) => {
        ctx.add_diagnostic_with_hint(span, CODE, MESSAGE, HINT);
      }
    }
  }
}

impl Handler<'_> for NoThisBeforeSuperHandler {
  fn class(&mut self, n: &Class, _ctx: &mut Context) {
    let is_derived = n.heritage.is_some();
    self.is_derived_class.push(is_derived);
  }

  fn class_exit(&mut self, _n: &Class, _ctx: &mut Context) {
    self.is_derived_class.pop();
  }

  fn method_definition(
    &mut self,
    n: &deno_ast::oxc::ast::ast::MethodDefinition,
    ctx: &mut Context,
  ) {
    if n.kind != MethodDefinitionKind::Constructor {
      return;
    }

    if !self.inside_derived_class() {
      return;
    }

    if let Some(body) = &n.value.body {
      check_constructor_body(body, ctx);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_this_before_super_valid() {
    assert_lint_ok! {
      NoThisBeforeSuper,
      r#"
class A {
  constructor() {
    this.a = 0;
  }
}
      "#,
      r#"
class A extends B {
  constructor() {
    super();
    this.a = 0;
  }
}
      "#,
      r#"
class A extends B {
  foo() {
    this.a = 0;
  }
}
      "#,
      r#"
class A extends B {
  constructor() {
    function foo() {
      this.bar();
    }
  }
}
      "#,
      r#"
class A extends B {
  constructor() {
    const foo = () => {
      this.bar();
    };
  }
}
      "#,
      r#"
class A extends B {
  constructor() {
    super({
      foo() {
        this.bar();
      }
    });
  }
}
      "#,

      // inline super class
      r#"
class A extends class extends B {
  constructor() {
    super();
    this.a = 0;
  }
} {
    constructor() {
      super();
      this.a = 0;
    }
}
      "#,

      // nested class
      r#"
class A extends B {
  constructor() {
    super();
    this.a = 0;
  }
  foo() {
    class C extends D {
      constructor() {
        super();
        this.c = 1;
      }
    }
  }
}
      "#,
    };
  }

  #[test]
  fn no_this_before_super_invalid() {
    assert_lint_err! {
      NoThisBeforeSuper,
      "class A extends B { constructor() { for (var a of b) super.foo(); } }": [
        { col: 53, message: MESSAGE, hint: HINT }
      ],
      "class A extends B { constructor() { for (const a of this.b) {} super(); } }": [
        { col: 52, message: MESSAGE, hint: HINT }
      ],
      "class A extends B { constructor() { while (a) { this.a = 0; } super(); } }": [
        { col: 48, message: MESSAGE, hint: HINT }
      ],
      r#"
class A extends B {
  constructor() {
    this.a = 0;
    super();
  }
}
      "#: [
        {
          line: 4,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    this.foo();
    super();
  }
}
      "#: [
        {
          line: 4,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    super.foo();
    super();
  }
}
    "#: [
        {
          line: 4,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    super(this.foo());
  }
}
    "#: [
        {
          line: 4,
          col: 10,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    super();
  }
}
class C extends D {
  constructor() {
    this.c = 42;
    super();
  }
}
    "#: [
        {
          line: 9,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends class extends B {
  constructor() {
    this.a = 0;
    super();
  }
} {
    constructor() {
      super();
      this.a = 0;
    }
}
      "#: [
        {
          line: 4,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends class extends B {
  constructor() {
    super();
    this.a = 0;
  }
} {
    constructor() {
      this.a = 0;
      super();
    }
}
      "#: [
        {
          line: 9,
          col: 6,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    super();
    this.a = 0;
  }
  foo() {
    class C extends D {
      constructor() {
        this.c = 1;
      }
    }
  }
}
      "#: [
        {
          line: 10,
          col: 8,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    this.a = 0;
    super();
  }
  foo() {
    class C extends D {
      constructor() {
        super();
        this.c = 1;
      }
    }
  }
}
      "#: [
        {
          line: 4,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A {
  constructor() {
    this.a = 0;
  }
  foo() {
    class C extends D {
      constructor() {
        this.c = 1;
      }
    }
  }
}
      "#: [
        {
          line: 9,
          col: 8,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    this.a = 0;
  }
  foo() {
    class C {
      constructor() {
        this.c = 1;
      }
    }
  }
}
      "#: [
        {
          line: 4,
          col: 4,
          message: MESSAGE,
          hint: HINT,
        }
      ],
      r#"
class A extends B {
  constructor() {
    super();
    this.a = 0;
    class C extends D {
      constructor() {
        this.c = 1;
      }
    }
  }
}
      "#: [
        {
          line: 8,
          col: 8,
          message: MESSAGE,
          hint: HINT,
        }
      ]
    };
  }
}
