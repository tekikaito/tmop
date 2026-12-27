//! The assistant inside TMOP (#342). It builds the request to a model the person chose, reads the
//! answer, and checks the answer before anything of it may be shown. All of that is pure code; the
//! network is behind the trait [`provider::Transport`], and [`net`] is the only thing that sends. The key
//! is kept by [`keystore`].
//!
//! In the window it is set up and tested in Settings, Assistant (`crate::ui::assistant`). Two pages ask it about the
//! PC, Candidates and Findings, each through [`ask`], and only after the person has seen the request. The measurement program `examples/assistant_eval`, which is no part of TMOP, has its own (rules 178 to 183
//! in TESTING.md).
//!
//! - [`provider`]: the shapes every provider shares, the key ([`provider::Secret`]) and the traits.
//! - [`openai`]: the first adapter, the chat interface that OpenAI, Ollama, LM Studio and
//!   llama.cpp share.
//! - [`request`]: the request for one of the two tasks, from the results of [`crate::tools`].
//! - [`answer`]: what of an answer may be shown.
//! - [`amount`]: whether a text holds a number with a unit.
//! - [`keystore`]: where the key is kept, with rules 170 to 177 and 187.
//! - [`ask`]: one question of a page, from what the page has to the checked answer.
//! - [`connect`]: from the settings, the key store and the network to one request.
//! - [`probe`]: the test, which finds out what a model can do.
//! - [`net`]: the network, through WinHTTP or the program `curl`.
//! - [`data`]: data as one line of JSON that no text in it can break out of.
//! - [`address`]: which address of a model is taken, where it leads, and whether a key may go there.
//! - [`config`]: the section `assistant` of the settings file.
//!
//! The rules (continuing the numbered list in TESTING.md):
//!
//! - **Rule 120, the key is never shown.** A [`provider::Secret`] prints as [`provider::MASK`] and
//!   cannot be serialized. The preview has the mask in its place. In what a server says, each part of
//!   the key is masked, and a text with the key in another spelling (letter case, URL or JSON escapes,
//!   invisible characters) is replaced as a whole ([`provider::Endpoint::scrub`]). A key that does not fit
//!   into a header is refused with a fixed message, and so is an address with a name, a password or a query
//!   in it (rule 162).
//! - **Rule 121, what is previewed is what is sent.** A request is made once, as an
//!   [`provider::Outgoing`]; the preview borrows its body, and [`provider::exchange`] sends that same
//!   value.
//! - **Rule 122, any answer of a server is a response or an error**, never a panic: an error status, an
//!   error in a good status (also in forms that are only tolerated), a page, cut-off JSON, wrong types,
//!   more than [`provider::MAX_RESPONSE_BYTES`].
//! - **Rule 123, thinking is not the answer.** What a model writes while it thinks (a field of its own,
//!   or a part that ends with `</think>`, with or without its beginning) is never taken for the answer;
//!   one JSON object as a whole is the answer, whatever is in its texts.
//!   No answer because the token limit was used up is an error of its own
//!   ([`provider::ProviderError::CutOffEmpty`]).
//! - **Rule 124, data comes only from the tools' results**, so after the privacy gate (rule 110), and
//!   text of the PC is only inside `pc_text` (rule 85). A list that was not read is "not readable",
//!   never empty and never 0; beside it stands whether everything it comes from was read, and if not the
//!   conclusion begins with what was not read. The data is one JSON document on the
//!   last line of the message, so nothing in it can end it. Marks that chat templates give a meaning (`<|im_start|>`, `[INST]`) are written with an escape in it; the results
//!   of tools go through the same function ([`data::DataLine`]).
//! - **Rule 125, fixed words.** The system message and the task are TMOP's own text with a version
//!   ([`request::PROMPT_VERSION`]); a changed text needs a new version. Nothing of the PC is in them.
//! - **Rule 126, bounded and said.** The messages have at most the characters the caller allows. One
//!   entry takes at most a quarter of that, and so do all sources of findings together. When there is
//!   no room, all entries are shortened before one is left out, and what room is left goes to the first
//!   ones in full. The least severe findings go first; of one severity those that any program could
//!   have written, then the last listed. Of the candidates the smallest go. What was shortened or left
//!   out is counted for the preview. With nothing to ask about, or no room for one entry, there is no
//!   request.
//! - **Rule 127, one answer format per request.** A JSON schema, plain JSON mode or neither, as the
//!   model can; without a schema the shape is described in the system message. A request with tools has
//!   no answer format, since some runtimes cannot combine them.
//! - **Rule 128, a suggestion is never less careful than TMOP.** Remove is possible only for *Safe to
//!   remove* without a warning of the delete check; anything else is set to *check* and marked, and its
//!   explanation is dropped. Unknown ids are dropped. Of two entries for one item the more careful
//!   suggestion holds, with its own text. The meaning of a text is not checked otherwise, so a page
//!   must always show TMOP's own level next to it.
//! - **Rule 129, no statement without evidence.** A statement without a finding id, or with one that
//!   was not sent, is dropped and counted. An unknown confidence is low. Only statements, and next
//!   steps with [`answer::Basis::Findings`], rest on findings. A next step without ids is general
//!   advice, and the explanations and what the model says was not measured are
//!   [`answer::ModelWords`]: a page must show them with their label, never as findings.
//! - **Rule 130, no number that TMOP did not send.** A text with a number with a unit, or a number right after a
//!   measured quantity ([`amount`], which has the known limits), is dropped, unless TMOP sent the same number
//!   with the same unit in its own words for a finding the statement names, or for the candidate explained. Next steps
//!   and what was not measured may have none. A number without a unit has to be somewhere in that entry, names too, or be the
//!   number of findings the statement names, directly before "problems", "issues" or "findings".
//!   Whether it says the right thing about the number is not checked.
//! - **Rule 131, an answer is plain, short text.** Invisible, control and direction characters are
//!   taken out, lengths and counts are bounded, and so is what is read to find the JSON
//!   ([`answer::MAX_ANSWER_BYTES`]); a cancel ends that too. An answer that is not the JSON asked for
//!   is "no checkable answer", and nothing of it is kept.
//! - **Rule 132, a chat can go on.** A tool call that cannot be read keeps its id, name and raw arguments and
//!   says why, and the others are not lost. An id TMOP makes up is in a chat only once. Fields only the provider understands ([`provider::Opaque`]) go
//!   back to it unchanged and are neither shown as an answer nor checked as one.
//! - **Rule 162, one plain form per address.** [`address::Address::parse`] takes only forms that every
//!   program reads the same way and refuses the others with a fixed reason. The text that was judged is
//!   the text that is sent to.
//! - **Rule 163, the place comes from the text alone.** This PC is a literal loopback address or exactly
//!   `localhost`; your network is a private or link-local address; everything else is the internet.
//! - **Rule 164, a key goes only where it may** ([`address::KeyRule`]): not over plain http to the
//!   internet, and with a warning over plain http in your network.
//! - **Rule 165, data that TMOP sends beyond this PC has a notice** with the host and the place
//!   ([`address::Notice`]). What a program on this PC passes on is not known to TMOP.
//! - **Rule 166, the mode is never trusted alone.** Only `remote` in the settings lets data leave this
//!   PC; `local` with another address is off ([`config::effective`]).
//! - **Rule 167, a damaged field costs only itself**, as long as the parser can read the file as JSON. What
//!   it cannot read costs the whole file, as in every other section. An unknown level of privacy is the
//!   most careful one.
//! - **Rule 168, no key in the settings.** There is no field for one, and an address that is refused is
//!   not kept, since it could have one in it. The names of unknown fields are not printed. A key typed into
//!   a field where it does not belong is not recognised.
//! - **Rule 169, a test counts only for what was tested**: the same address and the same model
//!   ([`config::Assistant::known`]).
//!
//! The network:
//!
//! - **Rule 140, a request goes out as it is.** Method, address, headers and body arrive unchanged, and
//!   nothing is added but `Host`, `Content-Length` and WinHTTP's `Connection`. The name of the program
//!   ([`provider::USER_AGENT`]) is set by the adapter, so the preview shows it.
//! - **Rule 141, one request, one server.** No redirect is followed, no sign-in answered, no cookie kept.
//! - **Rule 142, a request to this PC or into your network uses no proxy** and starts no search for one. The
//!   place of the checked address decides ([`provider::Outgoing::place`]). Only a request to the internet may
//!   use the proxy of the system.
//! - **Rule 143, the key is only in the request.** It is in no error, command line, environment or file.
//! - **Rule 144, a cancel ends a request at any point**, and closes the connection.
//! - **Rule 145, the total time always holds**, also when bytes keep coming. Until the connection stands
//!   there is a limit of its own ([`net::CONNECT_TIMEOUT`]).
//! - **Rule 146, no more than [`provider::MAX_RESPONSE_BYTES`] is kept**; a longer answer is an error.
//! - **Rule 147, a whole answer or a fixed error.** Any status is an answer. One that ends too early is
//!   none, and a part of a body is never returned. A length that cannot be read is an error.
//! - **Rule 148, what cannot be written as it is goes nowhere:** a line break in a header, a name in the
//!   address, a method that is neither `GET` nor `POST`.
//! - **Rule 149, curl is under control.** Only a `curl` in a whole path of PATH is started, without the
//!   variables that make it write secrets to a file. Its command line is fixed and no `.curlrc` is read.
//!   One that is missing, too old or cannot read its config is an error of its own, and sends nothing. It
//!   is killed and reaped when its request ends early.
//! - **Rule 150, only a right certificate gets the request.** One of an unknown authority, for another host
//!   or expired is no connection, and there is no way to accept one.
//! - **Rule 151, `Retry-After` is read as seconds or not at all**, and no text of a server can stand in for
//!   the status.
//! - **Rule 152, no other program gets an end of a pipe to curl**, also none that TMOP starts at that moment.
//! - **Rule 153, an answer without a status is not an answer** (HTTP/0.9).
//!
//! The parts together:
//!
//! - **Rule 185, a request exists only for a checked address.** [`provider::Endpoint`] is made from an
//!   [`address::Address`] and nothing else, and not with a key where [`address::KeyRule`] refuses one. Only
//!   an endpoint makes an [`provider::Outgoing`], with its own address, place and key, and nothing of it can
//!   be changed.
//! - **Rule 186, one way in.** [`connect::connect`] takes the settings, the key store and the network and gives
//!   a connection to exactly the address of the settings, or the reason why there is none. From a store it has
//!   the key of exactly that scheme, host and port. The key from the environment belongs to no address and
//!   goes to the one in the settings, where a key may go at all. When others can read the key on the way, the
//!   connection says so ([`connect::Connection::key_warning`]). Off, a refused address, a key that may not go there and an error of the key store all
//!   mean that nothing is sent.
//!
//! The tool loop is not here yet. [`provider::Message`] and [`provider::ToolSpec`] have what it needs.
//!
//! The page Settings, Assistant (`crate::ui::assistant`):
//!
//! - **Rule 196, off asks nobody.** While the assistant is off, or its address is refused, the page starts no
//!   thread, opens no key store and sends nothing. A key store is first asked when the key row is in view.
//! - **Rule 197, a test is fixed text, and each step is told as it is** ([`probe`]): ok with what was found,
//!   failed with the reason, or not run. Only an answer can say that the model cannot do something; after
//!   anything else that is not known, or stays as it was known before, with the time of that test. A test sends nothing about the PC.
//! - **Rule 198, a result belongs to what was tested.** It is saved only when the test ran to its end and the
//!   address and the model are still the same, and a stored or removed key drops it.
//! - **Rule 199, the notice in the header** is there exactly while TMOP can send data beyond this PC, with the
//!   end of the host and the place. The readouts go before the host is shortened.
//! - **Rule 200, a typed key does not stay.** Its field is masked and has no undo, and it is overwritten once
//!   the key is stored, when the assistant is switched off or its address leads elsewhere, and when the page is left.
//! - **Rule 201, an answer of the key store is told as it is**, and an error is never "no key".
//! - **Rule 202, two windows.** A TMOP that did not change this section saves the one that is in the file. The
//!   result of a test is written alone, into the file as it is, and not when that cannot be read.

pub mod address;
pub mod amount;
pub mod answer;
pub mod ask;
pub mod config;
pub mod connect;
pub mod data;
pub mod keystore;
pub mod net;
pub mod openai;
pub mod probe;
#[cfg(unix)]
mod program;
pub mod provider;
pub mod request;

#[cfg(test)]
mod props;
#[cfg(test)]
mod tests;
