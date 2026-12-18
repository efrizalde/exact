# Shop

Alder & Spindle is a clothing shop with a home page, paginated collections,
search, product pages and a cart. It reads every screen from declared sources
over one invented storefront API, so it runs without a server: the replies it
expects are files in its `data/` folder.

## What the app shows

| Tab | Route | What it shows |
| --- | --- | --- |
| Home | `/` | Collection chips, a featured collection, every collection and the best sellers |
| Home | `/collection/:handle` | A collection's products with sort chips and infinite-scroll paging (plus a **Load more** button if a page adds no new rows) |
| Home | `/product/:handle` | A product's variants, **Add to cart** and recommendations |
| Search | `/search` | Paged results for a query or an item code |
| Cart | `/cart` | The cart's lines with quantity buttons and the subtotal |

A collection and a product open on the Home tab's stack. The old paths
`/collections/:handle` and `/products/:handle` redirect to them. A product
that does not exist shows an error with **Retry**.

## Sources and replies

`app.contract` declares the API once and a source for each request. Every
request is a JSON `POST` to `https://shop.example/api`, a placeholder address
that nothing answers:

```contract
api shopApi:
  url "https://shop.example/api"
  method "POST"
  header "Content-Type" "application/json"
  body json

  source home(operationName: string, query: string, variables: NoVariables) -> HomeData:
    pointer "/data"
```

The seven sources are `home`, `collection`, `search`, `product`, `createCart`,
`addLines` and `updateLines`. Their replies are in `data/`: the home page, four
collection pages, four search pages, three products (one of them missing) and
five cart replies. The catalog holds 85 products, 81 of which match "jacket".
`generate_data.py` writes these files, and `generate_data.py --check` reports
any that are missing, edited or unexpected.

## Run the example

Copy `apps/shop` out of the checkout and work from the copy. `exact check`
admits the app for web, iOS, macOS, Android and Linux:

```sh
exact check app.contract
exact check ios app.contract
```

Open the app in a session and answer its first request with the reply from
`data/`. `exact requests` lists each request with its ticket:

```sh
exact open /
exact requests
exact answer 1 --body data/home.json
exact show home-scroll
exact close
```

`exact show home-scroll` prints the home page's text, from "Alder & Spindle"
through the collection names to **Best sellers** and its ten products. Each
later screen releases its own request, which you answer the same way.

To build the website, run:

```sh
exact --static-web build . --out site
```

The site sends its requests to `https://shop.example/api`. Serve the replies
from `data/` at that address, or answer them in a test, to browse it.

## Enter an item code

On the Search tab, enter an item code such as `jkt-12` and submit it. Two
app-owned modules, declared under `packages` in `app.json`, turn it into a
search for `JKT-12`:

| Module | Purpose |
| --- | --- |
| `local/item-entry` | A view with a prompt that emits the entered text as `entered(value)` |
| `local/item-code` | A service whose `normalize(value)` trims the text and upper-cases it |

Each module has an implementation for iOS, macOS, Android, web and Linux. See
[building an app-owned module](../../@main/modules/AUTHORING.md).
