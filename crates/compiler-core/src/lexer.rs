//! Character scanning with real source spans and token emission events.
use crate::trace::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Let,
    If,
    Else,
    While,
    Print,
    True,
    False,
    Ident(String),
    Integer(u64),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Equal,
    EqualEqual,
    BangEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    AndAnd,
    OrOr,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Semicolon,
    Eof,
}
impl TokenKind {
    pub fn name(&self) -> &str {
        match self {
            Self::Let => "let",
            Self::If => "if",
            Self::Else => "else",
            Self::While => "while",
            Self::Print => "print",
            Self::True => "true",
            Self::False => "false",
            Self::Ident(_) => "identifier",
            Self::Integer(_) => "integer",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Star => "*",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Bang => "!",
            Self::Equal => "=",
            Self::EqualEqual => "==",
            Self::BangEqual => "!=",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::AndAnd => "&&",
            Self::OrOr => "||",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::Semicolon => ";",
            Self::Eof => "end of file",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub id: TokenId,
    pub kind: TokenKind,
    pub span: Span,
}

pub(crate) fn scan(
    source: &str,
    tokens: &mut Vec<Token>,
    recorder: &mut Recorder,
) -> Result<(), Diagnostic> {
    let mut scanner = Scanner {
        source,
        at: 0,
        tokens,
        recorder,
        recording: true,
    };
    scanner.run()
}
/// Obtain lexical spans for live editor coloring, including a valid prefix of incomplete input.
pub fn tokens_for_highlighting(source: &str) -> Vec<Token> {
    let source = &source[..source.floor_char_boundary(source.len().min(65_536))];
    let mut tokens = vec![];
    let mut recorder = Recorder::new(0, Cancellation::default());
    let _ = Scanner {
        source,
        at: 0,
        tokens: &mut tokens,
        recorder: &mut recorder,
        recording: false,
    }
    .run();
    tokens
}
struct Scanner<'a> {
    source: &'a str,
    at: usize,
    tokens: &'a mut Vec<Token>,
    recorder: &'a mut Recorder,
    recording: bool,
}
impl Scanner<'_> {
    fn current(&self) -> Option<char> {
        self.source[self.at..].chars().next()
    }
    fn advance(&mut self) -> Result<(), Diagnostic> {
        if let Some(ch) = self.current() {
            let start = self.at;
            self.at += ch.len_utf8();
            if self.recording {
                self.recorder.emit(
                    Phase::Lexing,
                    "Read character",
                    format!("Advance scanner over {}", ch.escape_debug()),
                    Some(Span::new(start, self.at)),
                    None,
                    vec![],
                )?;
            }
        }
        Ok(())
    }
    fn emit(&mut self, start: usize, kind: TokenKind) -> Result<(), Diagnostic> {
        let span = Span::new(start, self.at);
        let id = TokenId(self.tokens.len());
        let lexeme = &self.source[span.range()];
        let item = VisualItem {
            id: ArtifactId::Token(id),
            phase: Phase::Lexing,
            kind: ItemKind::Token,
            label: if kind == TokenKind::Eof {
                "EOF".into()
            } else {
                lexeme.into()
            },
            detail: format!("{} · bytes {}..{}", kind.name(), span.start, span.end),
            span: Some(span),
            parent: None,
            links: vec![],
            changed: false,
        };
        self.tokens.push(Token { id, kind, span });
        if self.recording {
            self.recorder.emit(
                Phase::Lexing,
                "Emit token",
                item.detail.clone(),
                Some(span),
                Some(item.id),
                vec![Change::Put(item)],
            )
        } else {
            Ok(())
        }
    }
    fn run(&mut self) -> Result<(), Diagnostic> {
        while let Some(ch) = self.current() {
            let start = self.at;
            if ch.is_whitespace() {
                self.advance()?;
                continue;
            }
            if self.source[self.at..].starts_with("//") {
                while self.current().is_some_and(|c| c != '\n') {
                    self.advance()?;
                }
                continue;
            }
            if self.source[self.at..].starts_with("/*") {
                self.advance()?;
                self.advance()?;
                while self.current().is_some() && !self.source[self.at..].starts_with("*/") {
                    self.advance()?;
                }
                if self.current().is_none() {
                    return Err(Diagnostic::new(
                        Phase::Lexing,
                        Span::new(start, self.at),
                        "unterminated block comment",
                    ));
                }
                self.advance()?;
                self.advance()?;
                continue;
            }
            if ch.is_ascii_alphabetic() || ch == '_' {
                while self
                    .current()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    self.advance()?;
                }
                let text = &self.source[start..self.at];
                let kind = match text {
                    "let" => TokenKind::Let,
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    "while" => TokenKind::While,
                    "print" => TokenKind::Print,
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    _ => TokenKind::Ident(text.into()),
                };
                self.emit(start, kind)?;
                continue;
            }
            if ch.is_ascii_digit() {
                while self.current().is_some_and(|c| c.is_ascii_digit()) {
                    self.advance()?;
                }
                let n = self.source[start..self.at].parse::<u64>().map_err(|_| {
                    Diagnostic::new(
                        Phase::Lexing,
                        Span::new(start, self.at),
                        "integer literal exceeds the supported 64-bit range",
                    )
                })?;
                self.emit(start, TokenKind::Integer(n))?;
                continue;
            }
            let pair = self.source[self.at..].get(..2);
            let paired = match pair {
                Some("==") => Some(TokenKind::EqualEqual),
                Some("!=") => Some(TokenKind::BangEqual),
                Some("<=") => Some(TokenKind::LessEqual),
                Some(">=") => Some(TokenKind::GreaterEqual),
                Some("&&") => Some(TokenKind::AndAnd),
                Some("||") => Some(TokenKind::OrOr),
                _ => None,
            };
            if let Some(kind) = paired {
                self.advance()?;
                self.advance()?;
                self.emit(start, kind)?;
                continue;
            }
            let kind = match ch {
                '+' => TokenKind::Plus,
                '-' => TokenKind::Minus,
                '*' => TokenKind::Star,
                '/' => TokenKind::Slash,
                '%' => TokenKind::Percent,
                '!' => TokenKind::Bang,
                '=' => TokenKind::Equal,
                '<' => TokenKind::Less,
                '>' => TokenKind::Greater,
                '(' => TokenKind::LParen,
                ')' => TokenKind::RParen,
                '{' => TokenKind::LBrace,
                '}' => TokenKind::RBrace,
                ';' => TokenKind::Semicolon,
                _ => {
                    return Err(Diagnostic::new(
                        Phase::Lexing,
                        Span::new(start, start + ch.len_utf8()),
                        format!(
                            "unexpected character {ch:?}; identifiers use ASCII letters, digits, and underscores"
                        ),
                    ));
                }
            };
            self.advance()?;
            self.emit(start, kind)?;
        }
        self.emit(self.at, TokenKind::Eof)
    }
}
