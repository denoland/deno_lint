// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use super::{Context, LintRule};
use crate::handler::Handler;
use crate::tags::Tags;
use deno_ast::oxc::ast::ast::*;
use deno_ast::JSStrExt;
use deno_ast::ModuleSpecifier;
use derive_more::Display;
use std::ffi::OsStr;

#[derive(Debug)]
pub struct NoExternalImport;

const CODE: &str = "no-external-import";

#[derive(Display)]
enum NoExternalImportMessage {
  #[display(fmt = "Not allowed to import external resources")]
  Unexpected,
}

#[derive(Display)]
enum NoExternalImportHint {
  #[display(fmt = "Create a deps.ts file or use import maps")]
  CreateDependencyFile,
}

impl LintRule for NoExternalImport {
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
    let mut handler = NoExternalImportHandler;
    crate::handler::traverse_program(&mut handler, program, context);
  }
}

#[derive(Default)]
struct NoExternalImportHandler;

impl NoExternalImportHandler {
  fn check_import_path(&self, decl: &ImportDeclaration, ctx: &mut Context) {
    let Ok(parsed_src) =
      ModuleSpecifier::parse(&decl.source.value.to_str_lossy())
    else {
      return;
    };

    if matches!(parsed_src.scheme(), "node" | "bun") {
      return;
    }

    let maybe_file_path = ctx.specifier().to_file_path().ok();
    let file_stem = maybe_file_path
      .as_ref()
      .and_then(|p| p.file_stem())
      .and_then(OsStr::to_str);

    if file_stem != Some("deps") {
      ctx.add_diagnostic_with_hint(
        decl.span,
        CODE,
        NoExternalImportMessage::Unexpected,
        NoExternalImportHint::CreateDependencyFile,
      );
    }
  }
}

impl Handler<'_> for NoExternalImportHandler {
  fn import_declaration(
    &mut self,
    decl: &ImportDeclaration,
    ctx: &mut Context,
  ) {
    self.check_import_path(decl, ctx);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn no_external_import_valid() {
    assert_lint_ok! {
      NoExternalImport,
      "import { assertEquals } from './deps.ts'",
      "import { assertEquals } from 'deps.ts'",
      "import Foo from './deps.ts';",
      "import type { Foo } from './deps.ts';",
      "import type Foo from './deps.ts';",
      "import * as Foo from './deps.ts';",
      "import './deps.ts';",
      "const foo = await import('https://example.com');",
      // https://github.com/denoland/deno_lint/issues/1366
      // node: and bun: specifiers are built-ins, not external resources.
      "import { readFile } from 'node:fs/promises';",
      "import process from 'node:process';",
      "import { Database } from 'bun:sqlite';"
    };

    assert_lint_ok! {
      NoExternalImport,
      filename: if cfg!(windows) {
        "file:///c:/deps.ts"
      } else {
        "file:///deps.ts"
      },
      "import { assertEquals } from 'https://deno.land/std@0.126.0/testing/asserts.ts'"
    };
  }

  #[test]
  fn no_external_import_invalid() {
    assert_lint_err! {
      NoExternalImport,
      "import { assertEquals } from 'https://deno.land/std@0.126.0/testing/asserts.ts'": [
        {
          col: 0,
          message: NoExternalImportMessage::Unexpected,
          hint: NoExternalImportHint::CreateDependencyFile,
        },
      ],
      "import assertEquals from 'http://deno.land/std@0.126.0/testing/asserts.ts'": [
        {
          col: 0,
          message: NoExternalImportMessage::Unexpected,
          hint: NoExternalImportHint::CreateDependencyFile,
        },
      ],
      "import type { Foo } from 'https://example.com';": [
        {
          col: 0,
          message: NoExternalImportMessage::Unexpected,
          hint: NoExternalImportHint::CreateDependencyFile,
        },
      ],
      "import type Foo from 'https://example.com';": [
        {
          col: 0,
          message: NoExternalImportMessage::Unexpected,
          hint: NoExternalImportHint::CreateDependencyFile,
        },
      ],
      "import * as Foo from 'https://example.com';": [
        {
          col: 0,
          message: NoExternalImportMessage::Unexpected,
          hint: NoExternalImportHint::CreateDependencyFile,
        },
      ],
      "import 'https://example.com';": [
        {
          col: 0,
          message: NoExternalImportMessage::Unexpected,
          hint: NoExternalImportHint::CreateDependencyFile,
        },
      ],
    };
  }
}
