# Sign-in and secrets

An app can sign a person in to its own service and send that person's access token with its requests. Contract reads who is signed in and starts sign-in and sign-out, but it never holds the token: the host keeps the token and adds it to a request as the request leaves.

The sign-in flow depends on the host.

- **iOS** signs in with OAuth 2.0 and PKCE, in an app that keeps its records per account (see [Keep records per account](#keep-records-per-account)). The host stores the tokens in the Keychain.
- **The web** signs in through a cookie session that a server on the page's own origin keeps. The page never sees a token (see [Sign in on the web](#sign-in-on-the-web)).
- **Linux** supports a local provider for testing with an account-partitioned collection. Use `http://127.0.0.1:<port>` as the issuer, `/oauth/authorize` and `/oauth/token` on that issuer as the endpoints and `<app.id>:/oauth` as the callback. The only API request allowed is `GET <issuer>/api/me` with `Authorization: Bearer {secret:<auth.secret>}`.
- **Android and macOS** refuse an app that reads the account.

## Configure sign-in

The `auth` block in `app.json` describes the provider. This one is for an iOS app:

```json app.json
{
  "name": "Books",
  "app": { "id": "com.example.books", "name": "Books" },
  "auth": {
    "kind": "oauth2-pkce",
    "issuer": "https://id.example.com",
    "authorizationEndpoint": "https://id.example.com/oauth/authorize",
    "tokenEndpoint": "https://id.example.com/oauth/token",
    "clientId": "books-ios",
    "scopes": ["openid", "profile"],
    "callback": "com.example.books:/oauth",
    "secret": "auth.access_token"
  }
}
```

The `auth` block requires all the keys shown above and refuses unknown keys.

| Key | Value |
| --- | --- |
| `kind` | `"oauth2-pkce"`, the only kind. |
| `issuer` | The provider's HTTPS issuer URL (or loopback HTTP URL for `localhost` or `127.0.0.1`), with no user name, password or fragment. The token endpoint must name the same issuer (see [What the token endpoint returns](#what-the-token-endpoint-returns)). |
| `authorizationEndpoint`, `tokenEndpoint` | HTTPS URLs with no user name, password or fragment, and no reserved OAuth parameters in their query (`response_type`, `client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method` on the authorization URL; `grant_type`, `code`, `client_id`, `redirect_uri`, `code_verifier`, `refresh_token` on the token URL). HTTP is accepted for `localhost` and `127.0.0.1` (manifest checks also accept `[::1]`, which native OAuth rejects). |
| `clientId` | The app's client ID at the provider. |
| `scopes` | A non-empty list of non-empty strings without whitespace or control characters. |
| `callback` | The redirect URI registered with the provider: a private scheme in reverse-DNS form, such as `com.example.books:/oauth` or `com.example.books://oauth`. Its query cannot name `code`, `state`, `iss`, `error`, `error_description` or `error_uri`. |
| `secret` | The name that requests use for the access token, such as `auth.access_token`: 1 to 64 lowercase letters, digits, `.`, `_` or `-`, without a leading `.`. |

An optional `web` entry adds sign-in on the web (see [Sign in on the web](#sign-in-on-the-web)). Using the account without an `auth` block is refused with `app-auth-required`.

## Read the account

`exactAccount()` is a source that the host answers with the signed-in account. Declare a record type with any of the fields `state`, `subject` and `error`, all strings, and read it with a resource:

```contract
type Account = {
  state: string,
  subject: string,
  error: string,
}

component Books:
  resource account = exactAccount() as shape Account
  derive signedIn = account.state == "signed-in"
```

- `state` is `"signed-out"`, `"signed-in"`, `"locked"` or `"unavailable"` on iOS and Linux. On the web, the page's server answers it (see [Sign in on the web](#sign-in-on-the-web)).
- `subject` is the account's identifier at the provider, or `""` when no one is signed in.
- `error` gives the error code if the host cannot read the account store.
- Another field is refused with `type-account-shape`, so a token never reaches a Contract value. The resource takes no arguments and no `keep` (`type-account-keep`).

## Sign in and out

`exactSignIn()` and `exactSignOut()` are sources that an action sends into a mutation. The reply has any of the fields `ok`, `code`, `message` and `retryable`:

```contract
type AuthOutcome = {
  ok: bool,
  code: string,
  message: string,
  retryable: bool,
}

component Books:
  mutation signInAttempt as shape AuthOutcome
  mutation signOutAttempt as shape AuthOutcome
  action signIn:
    send signInAttempt = exactSignIn()
  action signOut:
    send signOutAttempt = exactSignOut()
```

On iOS, `exactSignIn()` opens the provider's sign-in page in a system sheet (`ASWebAuthenticationSession`) and exchanges the code for tokens with PKCE. `exactSignOut()` clears the stored tokens.

Both answer with a reply, whether they succeed or not. A sign-in that succeeds has `ok` true and the code `signed_in`, and a sign-out `signed_out`. One that does not has `ok` false, a code such as `access_denied` when the person cancels or `invalid_token_response` when the token endpoint's answer is not what Exact expects, a `message` to show, and `retryable`. The mutation holds an option until the first reply, so read it with `match`:

```contract
derive signInWhy = match signInAttempt { case some(r) => r.ok ? "" : r.message, case none => "" }
```

## Send the token with a request

A source adds the access token to a request with a `{secret:<name>}` placeholder in a header:

```contract
type Profile = {
  name: string,
}

source me() -> Profile:
  url "https://api.example.com/me"
  header "Authorization" "Bearer {secret:auth.access_token}"
```

- Use the name from `auth.secret` in `app.json` for the access token. It needs no separate grant.
- A placeholder works only in a header, never in the URL.
- On iOS the host fills the placeholder from the Keychain as the request leaves. With no token stored, as when no one is signed in, the request is refused before anything is sent. The Keychain item stays on the device and can be read only after the device is first unlocked.
- When a request gets a 401, or the token has expired, the host refreshes the token once and sends the request again. A refusal of the refresh token (`invalid_grant`) signs the person out.
- The web refuses a `{secret:…}` header with `web.static-required`. Send the request to the page's own server instead, and let it add the token (see [Sign in on the web](#sign-in-on-the-web)).

### Use another secret in a header

On iOS, a request can use a second header such as `header "X-Device-Key" "{secret:device.key}"`. Declare `secret.keep device.key` in the app's data module. If you put the grant only in `app.json`, the compiler reports `app-auth-source-secret`. The grant lets the host read the secret. The value must already be in the Keychain when the request leaves.

In `app.ts`, export the grants as a single string literal, with one grant per line.

```ts app.ts
export const grants = "secret.keep device.key";
```

If the app has no `app.ts` and uses a Rust data crate (`data/Cargo.toml`), return the literal from `grants()` in `data/src/lib.rs`.

```rust data/src/lib.rs
pub fn grants() -> &'static str {
    "secret.keep device.key"
}
```

### What the token endpoint returns

The token endpoint answers with JSON of at most 32 KiB, with these fields:

| Field | Value |
| --- | --- |
| `access_token` | The bearer token. |
| `token_type` | `"Bearer"`. |
| `subject` | The account's identifier, which `exactAccount()` reports. |
| `issuer` | The same issuer as `auth.issuer` in `app.json`. |
| `refresh_token` | Optional. Without one, an expired token means signing in again. |
| `expires_in` | Optional. The token's lifetime in whole seconds, zero or greater. |

`subject` and `issuer` are not part of a standard OAuth token response, so point `tokenEndpoint` at a server that adds them. An answer without them fails with `invalid_token_response`.

## Keep records per account

On iOS, sign-in works only in an app whose collection keeps separate records for each account, with `partition account keep-sealed`. [Keep data on the device](data.md#keep-records-in-a-collection) covers collections. This app signs in, shows the account's name from the API above, and keeps each account's books apart:

```contract
type Book = {
  id: string,
  title: string,
}

collection books: Book key id origin:
  order (title)
  partition account keep-sealed

component Books:
  state draft = ""
  resource account = exactAccount() as shape Account
  resource profile = me() when account.state == "signed-in" as shape Profile else empty(name="")
  mutation signInAttempt as shape AuthOutcome
  mutation signOutAttempt as shape AuthOutcome
  derive signedIn = account.state == "signed-in"
  derive signInWhy = match signInAttempt { case some(r) => r.ok ? "" : r.message, case none => "" }
  action signIn:
    send signInAttempt = exactSignIn()
  action signOut:
    send signOutAttempt = exactSignOut()
  action typeTitle(v: string):
    draft = v
  action add:
    if signedIn && draft.trim() != "":
      write books.add(Book(title=draft))
      draft = ""
  view:
    column gap=8:
      if !signedIn:
        button "Sign in" press=signIn disabled=pending(signInAttempt)
        if signInWhy != "":
          text `Sign-in failed: ${signInWhy}` role="status"
      if signedIn:
        text `Signed in as ${profile.name}`
        button "Sign out" press=signOut
        input value=draft input=typeTitle aria-label="Title"
        button "Add book" press=add
        list virtualized=true height=384 estimated-item-height=48:
          for b in books:
            row height=48:
              text b.title
```

With the `Account`, `AuthOutcome` and `Profile` types and the `me()` source from the sections above, and the `app.json` from [Configure sign-in](#configure-sign-in), `exact check ios app.contract` accepts this app.

- The collection opens only while an account is signed in. Signed out, it is closed and writes are refused.
- Signing out, or signing in as another account, closes the collection. The records stay on the device, in a folder for each account, and open again when that account signs in.
- `partition account keep-sealed` without an `auth` block is refused at the collection's declaration.

For an iOS app with an account partition, keep text fields simple. Use `value` and one `input` handler. Omit `submit`, `keycapture`, `keydown` and `hover`, and avoid combining `input` and `change` on one field.

This host also excludes gestures, drag handles, reorder lists, images, vector drawings (`svg`), alerts, dialogs, back guards, `copyText`, `orientationlock`, wake lock, list placement, share commands and `-exact-control-size`. You can [declare grants in `app.ts`](#use-another-secret-in-a-header), but the iOS account host cannot run TypeScript functions or bundle `app.ibc`. Run `exact check ios app.contract` to find unsupported features.

## Sign in on the web

On the web, a server on the page's origin signs the person in and keeps the tokens, and the browser holds only an `HttpOnly` session cookie. Add a `web` entry to the `auth` block, beside the keys above:

```json
"web": {
  "kind": "cookie-session",
  "session": "/auth/session",
  "signIn": "/auth/sign-in",
  "signOut": "/auth/sign-out"
}
```

Each path starts with a single `/` and stays on the page's origin. Omit fragments and percent escapes.

- The page sends a `GET` to `session`. The server returns JSON with the string fields `state`, `subject` and `error`. Only `"signed-in"` counts as signed in.
- `exactSignIn()` and `exactSignOut()` post to `signIn` and `signOut` with an `X-Exact-Account` header (`"exactSignIn"` or `"exactSignOut"`). The server returns JSON in the `AuthOutcome` shape. If sign-in returns `ok` true and a `location` string, the page opens that URL only if it belongs to the page's origin or the issuer's.

The page sends its own requests with the session cookie, so keep the API behind the same origin: the server checks the session and adds the bearer token when it calls the API. [Calling an API after web sign-in](../../@main/web/DATA.md#calling-an-api-after-web-sign-in) shows such a source.

Declare an account operation such as `exactAccount()` in Contract to enable the cookie session. Configuring `auth.web` alone leaves API requests anonymous.

All visits in one live document share an account. Direct entry waits for confirmation before starting API reads. The publisher refuses snapshots, split regions, embedding, fragments, `keep`, `event_streams` and a source that declares the reserved `Exact-Login` header. Routed account pages also refuse `persist`.

The same [cookie session protocol](../../@main/contract/reference/APP-JSON.md#web-cookie-sessions) applies with and without routes. Update existing backends before publishing.

1. Mint a fresh generation at every login, even for the same subject. Encode at least 128 random bits as unpadded base64url. Keep it on token refresh and use `none` when signed out.
2. Return the generation in `Exact-Login` with `Cache-Control: no-store` on the session GET. Without either header the page reports `error`, names the header in the console and sends no API request.
3. Before handling any same-origin API request or either account POST, compare `Exact-Login` with the cookie's login. On mismatch or a missing or malformed header, do nothing and return an empty `409` with `Exact-Login: changed` and `Cache-Control: no-store`.
4. Confirm every accepted response with the generation from the incoming cookie, including ordinary application conflicts. Never log it.

The page checks this header before displaying a reply. A change in this tab or another clears private answers and drafts and cancels outstanding work. Queued writes fail with `login-changed`. Web Locks and BroadcastChannel coordinate the tabs. A tab that opens under the same login leaves other tabs' drafts and answers in place. If a provider callback replaces the cookie directly, a tab may still show the previous account's local files until its next request or a peer's announcement.

## Standard sign-in packages

Built-in sign-in needs no [standard package](../../@main/modules/PACKAGES.md).

- On the web, `@exact/auth-session` opens a sign-in page in a popup. Native hosts refuse the package.
- On the web, [`@exact/sign-in`](../../@main/modules/PACKAGES.md#exactsign-in) passes each configured client ID to the corresponding provider. Load the provider's browser SDK before calling `signInWithApple` or `signInWithGoogle`. Native hosts refuse the package.
- Every host refuses `@exact/oauth` (`manifest-grant-scope-owed`) and `@exact/local-auth` (a biometric or passcode check).
