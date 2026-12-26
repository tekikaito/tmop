//! The assistant inside TMOP (#342). It builds the request to a model the person chose, reads the
//! answer, and checks the answer before anything of it may be shown. All of that is pure code; the
//! network is behind the trait [`provider::Transport`], and [`net`] is the only thing that sends.
//!
//! Nothing here is reachable from the window or the command line yet, and nothing calls [`net`].
//!
//! - [`provider`]: the shapes every provider shares, the key ([`provider::Secret`]) and the traits.
//! - [`openai`]: the first adapter, the chat interface that OpenAI, Ollama, LM Studio and
//!   llama.cpp share.
//! - [`request`]: the request for one of the two tasks, from the results of [`crate::tools`].
//! - [`answer`]: what of an answer may be shown.
//! - [`amount`]: whether a text holds a number with a unit.
//! - [`net`]: the network, through WinHTTP or the program `curl`.
//!
//! The rules (continuing the numbered list in TESTING.md):
//!
//! - **Rule 120, the key is never shown.** A [`provider::Secret`] prints as [`provider::MASK`] and
//!   cannot be serialized. The preview has the mask in its place. A provider's own error message is
//!   shown without any part of the key it quotes ([`provider::Endpoint::scrub`]). An address with a
//!   name, a password or a query in it, and a key that does not fit into a header, are refused with
//!   a fixed message.
//! - **Rule 121, what is previewed is what is sent.** A request is made once, as an
//!   [`provider::Outgoing`]; the preview borrows its body, and [`provider::exchange`] sends that same
//!   value.
//! - **Rule 122, any answer of a server is a response or an error**, never a panic: an error status,
//!   a page, cut-off JSON, wrong types, tool arguments that do not parse, more than
//!   [`provider::MAX_RESPONSE_BYTES`].
//! - **Rule 123, thinking is not the answer.** What a model writes while it thinks (a field of its
//!   own, or `<think>` before the answer) is never taken for the answer. No answer because the token
//!   limit was used up is an error of its own ([`provider::ProviderError::CutOffEmpty`]).
//! - **Rule 124, data comes only from the tools' results**, so after the privacy gate (rule 110), and
//!   text of the PC is only inside `pc_text` (rule 85). The data is one JSON document on the last line of
//!   the message, so nothing in it can end it, and marks that chat templates give a meaning
//!   (`<|im_start|>`, `[INST]`) are written with an escape in it.
//! - **Rule 125, fixed words.** The system message and the task are TMOP's own text with a version
//!   ([`request::PROMPT_VERSION`]); a changed text needs a new version. Nothing of the PC is in them.
//! - **Rule 126, bounded and said.** The messages have at most the characters the caller allows. One
//!   entry takes at most a quarter of that; a larger one loses its long fields and says `shortened`.
//!   Then the least severe findings go first (of equal ones the last listed), and of the candidates the
//!   smallest. What was left out is counted in the document and for the preview. With nothing to ask
//!   about, or no room for one entry, there is no request.
//! - **Rule 127, one answer format per request.** A JSON schema, plain JSON mode or neither, as the
//!   model can; without a schema the shape is described in the system message. A request with tools has
//!   no answer format, since some runtimes cannot combine them.
//! - **Rule 128, a suggestion is never less careful than TMOP.** Remove is possible only for *Safe to
//!   remove* without a warning of the delete check; anything else is set to *check* and marked. Unknown
//!   ids are dropped. Of two entries for one item the more careful suggestion holds.
//! - **Rule 129, no statement without evidence.** A statement without a finding id, or with one that
//!   was not sent, is dropped and counted. A next step with an unknown id is dropped; one without ids is
//!   marked as general advice. An unknown confidence is low.
//! - **Rule 130, no numbers of the model.** A text with a number with a unit ([`amount`]) is dropped,
//!   wherever in the answer it is.
//! - **Rule 131, an answer is plain, short text.** Invisible, control and direction characters are
//!   taken out, lengths and counts are bounded. An answer that is not the JSON asked for is "no
//!   checkable answer", and nothing of it is kept.
//!
//! The network:
//!
//! - **Rule 140, a request goes out as it is.** Method, address, headers and body arrive unchanged, and
//!   nothing is added but `Host`, `Content-Length` and WinHTTP's `Connection`.
//! - **Rule 141, one request, one server.** No redirect is followed, no sign-in answered, no cookie kept.
//! - **Rule 142, a request to this PC uses no proxy** and starts no search for one.
//! - **Rule 143, the key is only in the request.** It is in no error, command line, environment or file.
//! - **Rule 144, a cancel ends a request at any point**, and closes the connection.
//! - **Rule 145, the total time always holds**, also when bytes keep coming. Until the connection stands
//!   there is a limit of its own ([`net::CONNECT_TIMEOUT`]).
//! - **Rule 146, no more than [`provider::MAX_RESPONSE_BYTES`] is kept**; a longer answer is an error.
//! - **Rule 147, a whole answer or a fixed error.** Any status is an answer. One that ends too early is
//!   none, and a part of a body is never returned.
//! - **Rule 148, what cannot be written as it is goes nowhere:** a line break in a header, a name in the
//!   address, an address of this PC in a disguise (`127.1`).
//! - **Rule 149, curl is under control.** Its command line is fixed, no `.curlrc` is read, a curl that is
//!   missing or too old is an error of its own, and it is killed and reaped when its request ends early.
//!
//! The tool loop is not here yet. [`provider::Message`] and [`provider::ToolSpec`] have what it needs.

pub mod amount;
pub mod answer;
pub mod net;
pub mod openai;
pub mod provider;
pub mod request;

#[cfg(test)]
mod props;
#[cfg(test)]
mod tests;
