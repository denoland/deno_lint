// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use crate::tags::{self, Tags};
use deno_ast::oxc::ast::ast::{
  Expression, ImportDeclaration, ImportExpression, ObjectPropertyKind, Program,
  PropertyKey, WithClauseKeyword,
};

#[derive(Debug)]
pub struct NoImportAssertions;

const CODE: &str = "no-import-assertions";
const MESSAGE: &str =
  "The `assert` keyword is deprecated for import attributes";
const HINT: &str = "Instead use the `with` keyword";

impl LintRule for NoImportAssertions {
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
    let mut handler = NoImportAssertionsHandler;
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

struct NoImportAssertionsHandler;

impl Handler<'_> for NoImportAssertionsHandler {
  fn import_declaration(
    &mut self,
    import_decl: &ImportDeclaration,
    ctx: &mut Context,
  ) {
    if let Some(with_clause) = &import_decl.with_clause {
      if with_clause.keyword == WithClauseKeyword::Assert {
        // Report the `assert` keyword, which comes before the clause's span
        // (oxc's span starts at the `{`).
        let start = import_decl.span.start as usize;
        let end = (with_clause.span.start as usize).max(start);
        let keyword_start = ctx.source_text()[start..end]
          .rfind("assert")
          .map_or(with_clause.span.start, |pos| (start + pos) as u32);
        let keyword_span =
          deno_ast::oxc::span::Span::new(keyword_start, keyword_start + 6);
        ctx.add_diagnostic_with_hint(keyword_span, CODE, MESSAGE, HINT);
      }
    }
  }

  fn import_expression(
    &mut self,
    import_expr: &ImportExpression,
    ctx: &mut Context,
  ) {
    // Check if the options argument contains { assert: ... }
    if let Some(Expression::ObjectExpression(object_lit)) = &import_expr.options
    {
      for prop in object_lit.properties.iter() {
        if let ObjectPropertyKind::ObjectProperty(prop) = prop {
          match &prop.key {
            PropertyKey::StaticIdentifier(ident) => {
              if ident.name.as_str() == "assert" {
                ctx.add_diagnostic_with_hint(ident.span, CODE, MESSAGE, HINT);
              }
            }
            // A computed `["assert"]` isn't the `assert` keyword.
            PropertyKey::StaticStringLiteral(str_lit)
              if str_lit.value == "assert" =>
            {
              ctx.add_diagnostic_with_hint(str_lit.span, CODE, MESSAGE, HINT);
            }
            _ => (),
          }
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_import_assertions_valid() {
    assert_lint_ok! {
      NoImportAssertions,
      r#"import('./foo.js', { ["assert"]: { bar: 'bar' } });"#,
      r#"import foo from './foo.js';"#,
      r#"import foo from './foo.js' with { bar: 'bar' };"#,
      r#"import('./foo.js');"#,
      r#"import('./foo.js', { with: { bar: 'bar' } });"#,
      r#"import('./foo.js', { "with": { bar: 'bar' } });"#,
    };
  }

  #[test]
  fn no_import_assertions_invalid() {
    assert_lint_err! {
      NoImportAssertions,
      MESSAGE,
      HINT,
      r#"import foo from './foo.js' assert { bar: 'bar' };"#: [
        {
          line: 1,
          col: 27,
        },
      ],
      r#"import('./foo.js', { assert: { bar: 'bar' } });"#: [
        {
          line: 1,
          col: 21,
        },
      ],
      r#"import('./foo.js', { "assert": { bar: 'bar' } });"#: [
        {
          line: 1,
          col: 21,
        },
      ],
    };
  }
}
