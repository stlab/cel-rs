//! Compiles supplied modules into immutable factories without filesystem access or execution.
//!
//! ```
//! use adam_lang::{ModuleCompiler, ModulePath, ModuleSet, TypeRegistry};
//! let path: ModulePath = "constraints".parse()?;
//! let mut modules = ModuleSet::new();
//! modules.insert_source(path.clone(), "constraints.adm2", "sheet empty() {}")?;
//! modules.check_resolution().map_err(|errors| errors.into_iter().next().unwrap())?;
//! let compiled = ModuleCompiler::new(TypeRegistry::new(), cel_parser::OpLookup::new())
//!     .compile(modules).map_err(|mut errors| errors.remove(0))?;
//! assert!(compiled.template(&path, "empty").is_some());
//! # Ok::<(), adam_lang::ModuleDiagnostic>(())
//! ```

mod analysis;
pub(crate) mod checking;
pub(crate) mod compile;
mod resolve;

pub use checking::{
    ModuleCheckingReport, check_module, check_module_with_environment,
    check_recovered_source_with_environment,
};
pub use compile::{CompiledModules, ModuleCompiler, PreparedRoot, RootCell};

use std::{collections::HashMap, fmt, str::FromStr};

use cel_parser::SourceSpan;

use crate::{
    AdamAstParser, ModuleDiagnostic, SourceId, SourceLabel, SourceLocation, SourceMap,
    TypedTemplate, ast,
};

/// Identifies a supplied module by nonempty, `::`-separated identifiers.
///
/// Whitespace, literal tokens, raw identifiers, `_` alone, and `sheet`, `use`, `as`
/// are not path segments.
/// See the [module example](self).
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ModulePath(Vec<String>);

impl FromStr for ModulePath {
    /// Reports an invalid externally supplied module path.
    type Err = ModuleDiagnostic;

    /// Validates and retains every identifier segment.
    ///
    /// # Errors
    /// Rejects empty paths or invalid segments.
    /// - Complexity: O(n) path bytes.
    fn from_str(path: &str) -> Result<Self, Self::Err> {
        let segments: Vec<_> = path.split("::").collect();
        if !segments.iter().all(|segment| valid_identifier(segment)) {
            return Err(crate::composition::diagnostic("invalid module path"));
        }
        Ok(Self(segments.into_iter().map(str::to_owned).collect()))
    }
}

#[cfg(test)]
mod identifier_tests {
    use super::*;

    /// Module paths require lexical identifiers, not Boolean literal tokens.
    #[test]
    fn module_paths_reject_literal_tokens() {
        for path in ["true", "false", "a::true", "false::b"] {
            assert!(path.parse::<ModulePath>().is_err(), "{path}");
        }
        for path in ["if", "else", "Δ::constraints"] {
            assert_eq!(path.parse::<ModulePath>().unwrap().to_string(), path);
        }
    }
}

impl fmt::Display for ModulePath {
    /// Writes the validated path with `::` separators.
    ///
    /// - Complexity: O(n) path bytes.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, segment) in self.0.iter().enumerate() {
            if index != 0 {
                formatter.write_str("::")?;
            }
            formatter.write_str(segment)?;
        }
        Ok(())
    }
}

/// Checks one complete nonreserved module identifier without surrounding whitespace.
///
/// - Complexity: O(n) identifier bytes.
pub(crate) fn valid_identifier(name: &str) -> bool {
    if matches!(name, "" | "_" | "sheet" | "use" | "as") || name.starts_with("r#") {
        return false;
    }
    let Ok(stream) = name.parse::<proc_macro2::TokenStream>() else {
        return false;
    };
    let mut tokens = cel_parser::lex_lexer::LexLexer::new(stream.into_iter());
    matches!(tokens.next(), Some(cel_parser::lex_lexer::Token::Identifier(ident)) if ident == name)
        && tokens.next().is_none()
}

/// Owns parsed and native declarations under explicit module paths.
///
/// A module has at most one source file and may also contain native definitions.
/// Insertion parses syntax only. [`Self::check_resolution`] checks names and cycles,
/// not types, actual cells, executable bodies or graph solvability.
/// [`check_module`] adds borrowed, nonexecuting signature and body analysis.
/// See the [module example](self).
#[derive(Default)]
pub struct ModuleSet {
    entries: Vec<ModuleEntry>,
    indices: HashMap<ModulePath, usize>,
    sources: SourceMap,
    native_binding: Option<cel_parser::checking::HostTypeBinding>,
}

/// Owns a module's declared exports and explicit imports in authored order.
struct ModuleEntry {
    path: ModulePath,
    source: Option<SourceId>,
    imports: Vec<ast::UseDecl>,
    definitions: Vec<Definition>,
}

/// Owns one source or native definition without expanding inclusion edges.
struct Definition {
    name: String,
    body: DefinitionBody,
}

/// Distinguishes retained authored bodies from already checked native recipes.
enum DefinitionBody {
    Parsed {
        sheet: Box<ast::Sheet>,
        label: SourceLabel,
    },
    Native(TypedTemplate),
}

impl Definition {
    /// Borrows the parsed declaration's or programmatic template's genuine label.
    fn label(&self) -> &SourceLabel {
        match &self.body {
            DefinitionBody::Parsed { label, .. } => label,
            DefinitionBody::Native(template) => template.definition_label(),
        }
    }
}

impl ModuleSet {
    /// Selects the explicit catalog binding used for native-template type signatures.
    ///
    /// The binding belongs to the Adam checking environment's inner CEL catalog.
    /// A binding from another catalog produces incomplete checking, never guessed identity.
    /// - Complexity: O(n) destruction of any replaced binding's n nominal entries.
    ///
    /// # Examples
    /// ```
    /// let mut modules = adam_lang::ModuleSet::new();
    /// let environment = adam_lang::checking_environment(
    ///     &adam_lang::TypeRegistry::new(), &cel_parser::OpLookup::new()).unwrap();
    /// modules.set_native_binding(cel_parser::checking::HostTypeBinding::new(environment.cel()));
    /// ```
    pub fn set_native_binding(&mut self, binding: cel_parser::checking::HostTypeBinding) {
        self.native_binding = Some(binding);
    }

    /// Creates an empty supplied module collection.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses one source file and adds its declarations without executing expressions.
    ///
    /// A rejected insertion leaves existing declarations unchanged.
    /// # Errors
    /// Rejects malformed syntax or a second source file for the same module.
    /// Diagnostics own their source even after this collection is dropped.
    /// The collection does not retain rejected malformed source revisions.
    /// - Complexity: O(n) source and AST size, excluding embedded CEL parsing.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn insert_source(
        &mut self,
        path: ModulePath,
        file_name: &str,
        source: &str,
    ) -> Result<(), ModuleDiagnostic> {
        self.insert_source_at(path, file_name, source, 1)
    }

    /// Parses a source module with an immutable file line origin without executing expressions.
    ///
    /// A rejected insertion leaves existing declarations unchanged. Its diagnostic
    /// retains the rejected text and origin without adding it to the collection.
    /// Spans remain relative to the supplied text.
    /// - Precondition: `start_line` is one-based.
    /// - Complexity: O(n) source and AST size, excluding embedded CEL parsing.
    ///
    /// # Errors
    /// Rejects malformed syntax or a second source file for the same module.
    ///
    /// # Examples
    /// ```
    /// let mut modules = adam_lang::ModuleSet::new();
    /// modules.insert_source_at("app".parse()?, "loan.rs", "sheet app {}", 100)?;
    /// # Ok::<(), adam_lang::ModuleDiagnostic>(())
    /// ```
    pub fn insert_source_at(
        &mut self,
        path: ModulePath,
        file_name: &str,
        source: &str,
        start_line: u32,
    ) -> Result<(), ModuleDiagnostic> {
        debug_assert!(start_line > 0);
        if let Some(index) = self.indices.get(&path)
            && self.entries[*index].source.is_some()
        {
            return Err(crate::composition::diagnostic(
                "module already has a source file",
            ));
        }
        let parsed = AdamAstParser::new()
            .parse_module_str(source)
            .map_err(|error| rejected_source_error(file_name, source, start_line, &error))?;
        if let Some(error) = parsed.errors.first() {
            return Err(rejected_source_error(file_name, source, start_line, error));
        }
        let owner = self.sources.insert_at(file_name, source, start_line);
        let entry = self.entry(path);
        entry.source = Some(owner.clone());
        for item in parsed.items {
            match item {
                ast::ModuleItem::Use(import) => entry.imports.push(import),
                ast::ModuleItem::Sheet(sheet) => entry.definitions.push(Definition {
                    name: sheet.name.clone(),
                    body: DefinitionBody::Parsed {
                        label: label(&owner, sheet.name_span, &sheet.name),
                        sheet: Box::new(sheet),
                    },
                }),
                ast::ModuleItem::Error(_) => unreachable!("recovered errors rejected above"),
            }
        }
        Ok(())
    }

    /// Adds an immutable source-free definition to a supplied module.
    ///
    /// Native and parsed definitions share the module's export namespace.
    /// # Errors
    /// Rejects invalid identifiers or an already declared local definition.
    /// Duplicate errors retain the incoming and earlier declaration labels.
    /// - Complexity: O(d + b) existing local definitions and compared/copied name/label bytes.
    ///
    /// # Examples
    /// ```
    /// let mut modules = adam_lang::ModuleSet::new();
    /// let native = adam_lang::CompositionBuilder::new(adam_lang::TypeRegistry::new()).finish()?;
    /// modules.insert_template("native".parse()?, "empty", native)?;
    /// # Ok::<(), adam_lang::ModuleDiagnostic>(())
    /// ```
    pub fn insert_template(
        &mut self,
        path: ModulePath,
        name: &str,
        template: TypedTemplate,
    ) -> Result<(), ModuleDiagnostic> {
        if !valid_identifier(name) {
            return Err(crate::composition::diagnostic("invalid definition name"));
        }
        let entry = self.entry(path);
        if let Some(existing) = entry
            .definitions
            .iter()
            .find(|definition| definition.name == name)
        {
            return Err(ModuleDiagnostic {
                cause: None,
                message: "duplicate local definition".into(),
                labels: vec![
                    template.definition_label().clone(),
                    existing.label().clone(),
                ],
            });
        }
        entry.definitions.push(Definition {
            name: name.into(),
            body: DefinitionBody::Native(template),
        });
        Ok(())
    }

    /// Checks definition names, explicit imports and actual component-use cycles.
    ///
    /// Resolves imported bodies in their defining module. Aliases do not re-export.
    /// Checks every authored use, including unused definitions and conditional
    /// branches. Import-only cycles are valid. No expression executes.
    /// This phase does not check types, actual-cell bindings, executable bodies,
    /// branch eligibility or whole-graph validity.
    ///
    /// # Errors
    /// Reports duplicate names, missing modules/exports, uses of roots and actual-use
    /// cycles. Returned labels retain sources independently of this collection.
    /// - Complexity: O(n + p) time for file/body/branch declarations n and
    ///   qualified-name bytes p; O(d + i + u + p) additional space for definitions,
    ///   imports, uses and names.
    ///
    /// # Examples
    /// See the [module example](self).
    pub fn check_resolution(&self) -> Result<(), Vec<ModuleDiagnostic>> {
        resolve::resolve(self).map(|_| ())
    }

    /// Returns or creates the unique module entry for a validated path.
    ///
    /// - Complexity: Amortized O(p) path bytes.
    fn entry(&mut self, path: ModulePath) -> &mut ModuleEntry {
        let index = *self.indices.entry(path.clone()).or_insert_with(|| {
            let index = self.entries.len();
            self.entries.push(ModuleEntry {
                path,
                source: None,
                imports: Vec::new(),
                definitions: Vec::new(),
            });
            index
        });
        &mut self.entries[index]
    }
}

/// Labels an authored span while retaining its source owner.
///
/// - Complexity: O(n) label bytes.
fn label(source: &SourceId, span: ast::ExprSpan, text: &str) -> SourceLabel {
    SourceLabel {
        location: Some(SourceLocation {
            source: source.clone(),
            span: SourceSpan::from_proc_macro2_range(span.start, span.end),
        }),
        label: text.into(),
    }
}

/// Produces an owning diagnostic for a parser or CEL compiler span.
///
/// - Complexity: O(n) message bytes.
fn source_error(
    source: &SourceId,
    span: SourceSpan,
    message: impl fmt::Display,
) -> ModuleDiagnostic {
    let message = message.to_string();
    ModuleDiagnostic {
        cause: None,
        labels: vec![SourceLabel {
            location: Some(SourceLocation {
                source: source.clone(),
                span,
            }),
            label: message.clone(),
        }],
        message,
    }
}

/// Retains the parser's primary range and every secondary source label.
///
/// - Complexity: O(n) message and label bytes.
fn parse_error(source: &SourceId, error: &crate::ParseError) -> ModuleDiagnostic {
    let span = SourceSpan::from_proc_macro2_range(
        error.span(),
        error.end_span().unwrap_or_else(|| error.span()),
    );
    let mut diagnostic = source_error(source, span, error.message());
    diagnostic
        .labels
        .extend(error.secondary().iter().map(|secondary| SourceLabel {
            location: Some(SourceLocation {
                source: source.clone(),
                span: secondary.span,
            }),
            label: secondary.label.clone(),
        }));
    diagnostic
}

/// Retains rejected text and its line origin through the returned diagnostic's labels.
///
/// - Precondition: `start_line` is one-based.
/// - Complexity: O(f + t + l) file name, source text and diagnostic label bytes.
fn rejected_source_error(
    file_name: &str,
    text: &str,
    start_line: u32,
    error: &crate::ParseError,
) -> ModuleDiagnostic {
    let owner = SourceMap::new().insert_at(file_name, text, start_line);
    parse_error(&owner, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Retains only accepted source revisions while each failure owns its diagnostic source.
    #[test]
    fn rejected_source_revisions_do_not_enter_the_source_collection() {
        let mut modules = ModuleSet::new();
        let template = crate::CompositionBuilder::new(crate::TypeRegistry::new())
            .finish()
            .unwrap();
        modules
            .insert_template("app".parse().unwrap(), "helper", template)
            .unwrap();
        let mut retained_error = None;
        for revision in 0..8u32 {
            let source = if revision % 2 == 0 {
                format!("sheet broken( // revision {revision}")
            } else {
                format!("sheet broken {{ cell x: ; }} // revision {revision}")
            };
            let error = modules
                .insert_source_at(
                    "app".parse().unwrap(),
                    &format!("rejected-{revision}.adm2"),
                    &source,
                    100 + revision,
                )
                .unwrap_err();
            assert_eq!(
                modules.sources.sources().len(),
                0,
                "failed revision {revision} retained"
            );
            assert_eq!(
                error.labels[0]
                    .location
                    .as_ref()
                    .unwrap()
                    .source
                    .start_line(),
                100 + revision,
            );
            retained_error = Some(error);
        }
        modules
            .insert_source(
                "app".parse().unwrap(),
                "accepted.adm2",
                "sheet wrapper() { relationship helper(); }",
            )
            .unwrap();
        assert_eq!(modules.sources.sources().len(), 1);
        assert_eq!(modules.sources.sources()[0].file_name(), "accepted.adm2");
        modules.check_resolution().unwrap();
        drop(modules);

        let error = retained_error.unwrap();
        let location = error.labels[0].location.as_ref().unwrap();
        assert_eq!(location.source.file_name(), "rejected-7.adm2");
        assert_eq!(location.source.start_line(), 107);
        assert_eq!(
            location.source.text(),
            "sheet broken { cell x: ; } // revision 7"
        );
        assert_eq!(
            &location.source.text()[location.span.to_byte_range(location.source.text())],
            ";"
        );
    }
}
