use deno_ast::SourceRange;
use deno_ast::SourceRanged;
use deno_ast::SourceRangedForSpanned;
use deno_ast::SourceTextInfoProvider;
// Copyright 2018-2024 the Deno authors. All rights reserved. MIT license.

use deno_ast::swc::common::comments::Comment;
use deno_ast::swc::common::comments::CommentKind;
use deno_ast::view as ast_view;
use deno_ast::RootNode;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;

pub type LineIgnoreDirective = IgnoreDirective<Line>;
pub type FileIgnoreDirective = IgnoreDirective<File>;

pub enum Line {}
pub enum File {}
pub trait DirectiveKind {}
impl DirectiveKind for Line {}
impl DirectiveKind for File {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnoreDirective<T: DirectiveKind> {
  range: SourceRange,
  codes: HashMap<String, CodeStatus>,
  _marker: std::marker::PhantomData<T>,
}

impl<T: DirectiveKind> IgnoreDirective<T> {
  pub fn range(&self) -> SourceRange {
    self.range
  }

  /// If the directive has no codes specified, it means all the rules should be
  /// ignored.
  pub fn ignore_all(&self) -> bool {
    self.codes.is_empty()
  }

  pub fn codes(&self) -> &HashMap<String, CodeStatus> {
    &self.codes
  }

  pub fn has_code(&self, code: &str) -> bool {
    self.codes.contains_key(code)
  }

  pub fn check_used(&mut self, diagnostic_code: &str) -> bool {
    if let Some(status) = self.codes.get_mut(diagnostic_code) {
      status.mark_as_used();
      true
    } else {
      false
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CodeStatus {
  pub used: bool,
}

impl CodeStatus {
  fn mark_as_used(&mut self) {
    self.used = true;
  }
}

pub fn parse_line_ignore_directives(
  ignore_diagnostic_directive: &str,
  program: ast_view::Program,
) -> HashMap<usize, LineIgnoreDirective> {
  let comment_container = program.comment_container();
  let comments = comment_container.all_comments().collect::<Vec<_>>();
  let text_info = program.text_info();

  comments
    .iter()
    .enumerate()
    .filter_map(|(index, comment)| {
      let mut directive =
        parse_ignore_comment(ignore_diagnostic_directive, comment, true)?;

      if comment.kind == CommentKind::Line
        && has_ignore_reason(ignore_diagnostic_directive, comment)
      {
        // An explicit `--` reason may continue through adjacent line comments.
        // A blank line, block comment, or another directive ends the reason.
        let mut previous_comment = *comment;
        for next_comment in &comments[index + 1..] {
          let previous_line =
            text_info.line_index(previous_comment.range().end);
          let next_line = text_info.line_index(next_comment.range().start);
          let is_next_line = next_line == previous_line + 1;
          let is_new_directive =
            is_ignore_comment(ignore_diagnostic_directive, next_comment);

          if next_comment.kind != CommentKind::Line
            || !is_next_line
            || is_new_directive
          {
            break;
          }

          directive.range =
            SourceRange::new(directive.range.start, next_comment.range().end);
          previous_comment = next_comment;
        }
      }

      // Key by the line the comment *ends* on so that the directive applies
      // to the following line. This matters for block comments (`/* ... */`)
      // and explanations that span multiple line comments.
      Some((text_info.line_index(directive.range().end), directive))
    })
    .collect()
}

pub fn parse_file_ignore_directives(
  ignore_global_directive: &str,
  program: ast_view::Program,
) -> Option<FileIgnoreDirective> {
  // We want to get a file's leading comments, even if they come after a
  // shebang. There are three cases:
  // 1. No shebang. The file's leading comments are the program's leading
  //    comments.
  // 2. Shebang, and the program has statements or declarations. The file's
  //    leading comments are really the first statment/declaration's leading
  //    comments.
  // 3. Shebang, and the program is empty. The file's leading comments are the
  //    program's trailing comments.
  let (has_shebang, first_item_range) = match program {
    ast_view::Program::Module(module) => (
      module.shebang().is_some(),
      module.body.first().map(SourceRanged::range),
    ),
    ast_view::Program::Script(script) => (
      script.shebang().is_some(),
      script.body.first().map(SourceRanged::range),
    ),
  };

  let comments = program.comment_container();
  let mut initial_comments = match (has_shebang, first_item_range) {
    (false, _) => comments.leading_comments(program.start()),
    (true, Some(range)) => comments.leading_comments(range.start),
    (true, None) => comments.trailing_comments(program.end()),
  };
  initial_comments.find_map(|comment| {
    parse_ignore_comment(ignore_global_directive, comment, false)
  })
}

fn parse_ignore_comment<T: DirectiveKind>(
  ignore_diagnostic_directive: &str,
  comment: &Comment,
  allow_block_comment: bool,
) -> Option<IgnoreDirective<T>> {
  // Line ignore directives may also be written as block comments, since
  // those are the only form available inside JSX children, e.g.
  // `{/* deno-lint-ignore react-no-danger */}`. File-level directives must
  // still be line comments.
  if comment.kind != CommentKind::Line
    && !(allow_block_comment && comment.kind == CommentKind::Block)
  {
    return None;
  }

  let comment_text = comment.text.trim();

  if let Some(prefix) = comment_text.split_whitespace().next() {
    if prefix == ignore_diagnostic_directive {
      let comment_text = comment_text
        .strip_prefix(ignore_diagnostic_directive)
        .unwrap();

      static IGNORE_COMMENT_REASON_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"\s*--.*").unwrap());

      // remove ignore reason
      let comment_text_without_reason =
        IGNORE_COMMENT_REASON_RE.replace_all(comment_text, "");

      static IGNORE_COMMENT_CODE_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r",\s*|\s").unwrap());

      let comment_text =
        IGNORE_COMMENT_CODE_RE.replace_all(&comment_text_without_reason, ",");
      let codes = comment_text
        .split(',')
        .filter_map(|code| {
          if code.is_empty() {
            None
          } else {
            let code = code.trim().to_string();
            Some((code, CodeStatus::default()))
          }
        })
        .collect();

      return Some(IgnoreDirective::<T> {
        range: comment.range(),
        codes,
        _marker: std::marker::PhantomData,
      });
    }
  }

  None
}

fn has_ignore_reason(
  ignore_diagnostic_directive: &str,
  comment: &Comment,
) -> bool {
  is_ignore_comment(ignore_diagnostic_directive, comment)
    && comment
      .text
      .trim()
      .strip_prefix(ignore_diagnostic_directive)
      .is_some_and(|text| text.contains("--"))
}

fn is_ignore_comment(
  ignore_diagnostic_directive: &str,
  comment: &Comment,
) -> bool {
  comment
    .text
    .split_whitespace()
    .next()
    .is_some_and(|prefix| prefix == ignore_diagnostic_directive)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::test_util;

  fn code_map(
    codes: impl IntoIterator<Item = &'static str>,
  ) -> HashMap<String, CodeStatus> {
    codes
      .into_iter()
      .map(|code| (code.to_string(), CodeStatus::default()))
      .collect()
  }

  #[test]
  fn test_parse_line_ignore_comments() {
    let source_code = r#"
// deno-lint-ignore no-explicit-any no-empty no-debugger
function foo(): any {}

// not-deno-lint-ignore no-explicit-any
function foo(): any {}

// deno-lint-ignore no-explicit-any, no-empty, no-debugger
function foo(): any {}

// deno-lint-ignore no-explicit-any,no-empty,no-debugger
function foo(): any {}

export function deepAssign(
target: Record<string, any>,
...sources: any[]
): // deno-lint-ignore ban-types
Object | undefined {}

// deno-lint-ignore no-explicit-any no-empty no-debugger -- reason for ignoring
function foo(): any {}
  "#;

    test_util::parse_and_then(source_code, |program| {
      let line_directives =
        parse_line_ignore_directives("deno-lint-ignore", program);

      assert_eq!(line_directives.len(), 5);
      let d = line_directives.get(&1).unwrap();
      assert_eq!(
        d.codes,
        code_map(["no-explicit-any", "no-empty", "no-debugger"])
      );
      let d = line_directives.get(&7).unwrap();
      assert_eq!(
        d.codes,
        code_map(["no-explicit-any", "no-empty", "no-debugger"])
      );
      let d = line_directives.get(&10).unwrap();
      assert_eq!(
        d.codes,
        code_map(["no-explicit-any", "no-empty", "no-debugger"])
      );
      let d = line_directives.get(&16).unwrap();
      assert_eq!(d.codes, code_map(["ban-types"]));
      let d = line_directives.get(&19).unwrap();
      assert_eq!(
        d.codes,
        code_map(["no-explicit-any", "no-empty", "no-debugger"])
      );
    });
  }

  #[test]
  fn test_parse_block_comment_line_ignore_directives() {
    // Block comments are the only comment form available inside JSX
    // children, so they must work as line ignore directives. See
    // https://github.com/denoland/deno_lint/issues/1452
    let source_code = r#"
/* deno-lint-ignore no-explicit-any */
const a: any = 1;

/* deno-lint-ignore
   no-empty */
function foo() {}
"#;

    test_util::parse_and_then(source_code, |program| {
      let line_directives =
        parse_line_ignore_directives("deno-lint-ignore", program);

      assert_eq!(line_directives.len(), 2);
      // Single-line block comment on line 1 (0-indexed) suppresses line 2.
      let d = line_directives.get(&1).unwrap();
      assert_eq!(d.codes, code_map(["no-explicit-any"]));
      // Multi-line block comment is keyed by the line it *ends* on (5),
      // so it suppresses the following line.
      let d = line_directives.get(&5).unwrap();
      assert_eq!(d.codes, code_map(["no-empty"]));
    });
  }

  #[test]
  fn test_parse_multiline_line_ignore_explanation() {
    let source_code = r#"
// deno-lint-ignore no-explicit-any -- This explanation is continued on the
// next line because it is too long for a single line.
const value: any = 1;

// deno-lint-ignore no-empty -- First directive.
// deno-lint-ignore no-explicit-any -- Second directive.
const other: any = 2;

// deno-lint-ignore no-debugger -- A blank line ends the explanation.

// This comment is not part of the explanation.
debugger;
"#;

    test_util::parse_and_then(source_code, |program| {
      let line_directives =
        parse_line_ignore_directives("deno-lint-ignore", program);

      assert_eq!(line_directives.len(), 4);
      let d = line_directives.get(&2).unwrap();
      assert_eq!(d.codes, code_map(["no-explicit-any"]));
      let d = line_directives.get(&5).unwrap();
      assert_eq!(d.codes, code_map(["no-empty"]));
      let d = line_directives.get(&6).unwrap();
      assert_eq!(d.codes, code_map(["no-explicit-any"]));
      let d = line_directives.get(&9).unwrap();
      assert_eq!(d.codes, code_map(["no-debugger"]));
    });
  }

  #[test]
  fn test_block_comment_not_a_file_directive() {
    // Block comments must not act as file-level ignore directives.
    test_util::parse_and_then("/* deno-lint-ignore-file */", |program| {
      let file_directive =
        parse_file_ignore_directives("deno-lint-ignore-file", program);
      assert!(file_directive.is_none());
    });
  }

  #[test]
  fn test_parse_global_ignore_directives() {
    test_util::parse_and_then("// deno-lint-ignore-file", |program| {
      let file_directive =
        parse_file_ignore_directives("deno-lint-ignore-file", program).unwrap();

      assert!(file_directive.codes.is_empty());
    });

    test_util::parse_and_then(
      "// deno-lint-ignore-file -- reason for ignoring",
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();

        assert!(file_directive.codes.is_empty());
      },
    );

    test_util::parse_and_then("// deno-lint-ignore-file foo", |program| {
      let file_directive =
        parse_file_ignore_directives("deno-lint-ignore-file", program).unwrap();

      assert_eq!(file_directive.codes, code_map(["foo"]));
    });

    test_util::parse_and_then(
      "// deno-lint-ignore-file foo -- reason for ignoring",
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();

        assert_eq!(file_directive.codes, code_map(["foo"]));
      },
    );

    test_util::parse_and_then("// deno-lint-ignore-file foo bar", |program| {
      let file_directive =
        parse_file_ignore_directives("deno-lint-ignore-file", program).unwrap();

      assert_eq!(file_directive.codes, code_map(["foo", "bar"]));
    });

    test_util::parse_and_then(
      r#"
// deno-lint-ignore-file foo
// deno-lint-ignore-file bar
"#,
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();

        assert_eq!(file_directive.codes, code_map(["foo"]));
      },
    );

    test_util::parse_and_then(
      r#"
const x = 42;
// deno-lint-ignore-file foo
"#,
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program);

        assert!(file_directive.is_none());
      },
    );

    test_util::parse_and_then(
      "#!/usr/bin/env -S deno run\n// deno-lint-ignore-file",
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();
        assert!(file_directive.codes.is_empty());
      },
    );

    test_util::parse_and_then(
      "#!/usr/bin/env -S deno run\n// deno-lint-ignore-file -- reason for ignoring",
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();
        assert!(file_directive.codes.is_empty());
      },
    );

    test_util::parse_and_then(
      "#!/usr/bin/env -S deno run\n// deno-lint-ignore-file\nconst a = 42;",
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();
        assert!(file_directive.codes.is_empty());
      },
    );

    test_util::parse_and_then(
      "#!/usr/bin/env -S deno run\n// deno-lint-ignore-file -- reason for ignoring\nconst a = 42;",
      |program| {
        let file_directive =
          parse_file_ignore_directives("deno-lint-ignore-file", program)
            .unwrap();
        assert!(file_directive.codes.is_empty());
      },
    );
  }
}
