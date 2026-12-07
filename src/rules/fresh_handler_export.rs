// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use crate::tags::{self, Tags};
use deno_ast::oxc::ast::ast::*;

#[derive(Debug)]
pub struct FreshHandlerExport;

const CODE: &str = "fresh-handler-export";
const MESSAGE: &str =
  "Fresh only recognizes \"handler\", \"handlers\", and \"config\" exports in route files.";
const HINT: &str = "Rename this export or move it out of the route file.";
const ALLOWED_EXPORTS: &[&str] = &["handler", "handlers", "config"];

impl LintRule for FreshHandlerExport {
  fn tags(&self) -> Tags {
    &[tags::FRESH]
  }

  fn code(&self) -> &'static str {
    CODE
  }

  fn lint_program_with_ast_view<'a>(
    &self,
    context: &mut Context<'a>,
    program: &Program<'a>,
  ) {
    let mut handler = FreshHandlerExportHandler;
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

struct FreshHandlerExportHandler;

impl Handler<'_> for FreshHandlerExportHandler {
  fn export_declaration(
    &mut self,
    export_decl: &ExportDeclaration,
    ctx: &mut Context,
  ) {
    // Fresh only considers components in the routes/ folder to be
    // server components.
    let Some(mut path_segments) = ctx.specifier().path_segments() else {
      return;
    };
    if !path_segments.any(|part| part == "routes") {
      return;
    }

    let (name, span) = match &export_decl.declaration {
      Declaration::VariableDeclaration(var_decl) => {
        if let Some(first) = var_decl.declarations.first() {
          if let BindingPattern::BindingIdentifier(ident) = &first.id {
            (ident.name.as_str(), ident.span)
          } else {
            return;
          }
        } else {
          return;
        }
      }
      Declaration::FunctionDeclaration(fn_decl) => {
        if let Some(id) = &fn_decl.id {
          (id.name.as_str(), id.span)
        } else {
          return;
        }
      }
      _ => return,
    };

    if !ALLOWED_EXPORTS.contains(&name) {
      ctx.add_diagnostic_with_hint(span, CODE, MESSAGE, HINT);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn fresh_handler_export_name() {
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///foo.jsx",
      "const handler = {}",
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///foo.jsx",
      "function handler() {}",
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///foo.jsx",
      "export const handler = {}",
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///foo.jsx",
      "export const handlers = {}",
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///foo.jsx",
      "export function handlers() {}",
    );

    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/foo.jsx",
      "export const handler = {}",
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/foo.jsx",
      "export function handler() {}",
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/foo.jsx",
      "export async function handler() {}",
    );

    // Both "handler" and "handlers" are valid in Fresh 2.x
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/index.tsx",
      r#"export const handlers = {}"#,
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/index.tsx",
      r#"export function handlers() {}"#,
    );
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/index.tsx",
      r#"export async function handlers() {}"#,
    );

    // `config` (`RouteConfig`) is a recognized Fresh route export and must not
    // be flagged. Regression test for the whitelist false positive.
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/index.tsx",
      r#"export const config = {}"#,
    );

    // A default export is the route component, which Fresh recognizes; it is a
    // different AST node and is never flagged by this rule.
    assert_lint_ok!(
      FreshHandlerExport,
      filename: "file:///routes/index.tsx",
      r#"export default function Page() {}"#,
    );

    // Unknown export names should be flagged
    assert_lint_err!(FreshHandlerExport, filename: "file:///routes/index.tsx",  r#"export const foo = {}"#: [
    {
      col: 13,
      message: MESSAGE,
      hint: HINT,
    }]);
    assert_lint_err!(FreshHandlerExport, filename: "file:///routes/index.tsx",  r#"export function bar() {}"#: [
    {
      col: 16,
      message: MESSAGE,
      hint: HINT,
    }]);
    assert_lint_err!(FreshHandlerExport, filename: "file:///routes/index.tsx",  r#"export async function baz() {}"#: [
    {
      col: 22,
      message: MESSAGE,
      hint: HINT,
    }]);
  }
}
