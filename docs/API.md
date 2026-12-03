# VibeMAP plugin API

Other plugins can put their own things on the VibeMAP web map:
- **layers** of markers (points, areas, lines, circles, rectangles) with categories, tooltips and popups;
- **widgets**: small windows on the map, such as a clock, weather, stats or lists;
- **particle effects**: moving flow fields, emitters and paths ([guide](EFFECTS.md)).

Everything is declarative: you describe what to show and VibeMAP's web UI draws it, with the
same styling and animation as the rest of the map. A plugin never sends HTML or scripts, so
nothing it sends can break the page or attack viewers.

- [Setup](#setup)
- [Basics: ownership, threads and lifecycle](#basics)
- [Layers and categories](#layers-and-categories)
- [Markers](#markers)
- [Popups and rich text](#popups-and-rich-text)
- [Widgets](#widgets)
- [Particle effects](#particle-effects)
- [Icons](#icons)
- [Limits and validation](#limits-and-validation)
- [A complete example](#a-complete-example)

## Setup

The API is published on [JitPack](https://jitpack.io/#bladestech/VibeMAP) as
`com.github.bladestech:VibeMAP`. Use a release tag as the version: the API is published from `v0.2.1` on. A commit hash also
works for unreleased changes.

It is a **compile-only** dependency: the classes come from the VibeMAP plugin on the server,
so never shade it into your jar.

**Gradle (Kotlin DSL)**

```kotlin
repositories {
    maven("https://repo.papermc.io/repository/maven-public/")
    maven("https://jitpack.io")
}

dependencies {
    compileOnly("io.papermc.paper:paper-api:26.1.2.build.74-stable")
    compileOnly("com.github.bladestech:VibeMAP:v0.4.0")
}
```

**Gradle (Groovy)**

```groovy
repositories {
    maven { url 'https://repo.papermc.io/repository/maven-public/' }
    maven { url 'https://jitpack.io' }
}

dependencies {
    compileOnly 'com.github.bladestech:VibeMAP:v0.4.0'
}
```

**Maven**

```xml
<repositories>
  <repository>
    <id>jitpack.io</id>
    <url>https://jitpack.io</url>
  </repository>
</repositories>

<dependency>
  <groupId>com.github.bladestech</groupId>
  <artifactId>VibeMAP</artifactId>
  <version>v0.4.0</version>
  <scope>provided</scope>
</dependency>
```

Javadoc for each version is served by JitPack at
`https://jitpack.io/com/github/bladestech/VibeMAP/<version>/javadoc/`.

### Declare the dependency

VibeMAP is a Paper plugin, so your plugin has to load after it and see its classes.

**`paper-plugin.yml`** (recommended):

```yaml
dependencies:
  server:
    VibeMAP:
      load: BEFORE        # VibeMAP enables first
      required: false     # true if your plugin is useless without the map
      join-classpath: true
```

**`plugin.yml`** (classic Bukkit plugins):

```yaml
softdepend: [VibeMAP]     # or depend: [VibeMAP] if the map is required
```

> [!NOTE]
> The `paper-plugin.yml` form follows Paper's documented classpath rules. The `plugin.yml`
> form has not been tested with VibeMAP yet: if `VibeMapAPI` can't be found at runtime, switch to
> `paper-plugin.yml` and please open an issue.

## Basics

### Getting the API

```java
@Override
public void onEnable() {
    if (getServer().getPluginManager().getPlugin("VibeMAP") == null) {
        getLogger().info("VibeMAP not installed, map features off");
        return;
    }
    VibeMapAPI map = VibeMapAPI.get().forPlugin(this);
    // ... create layers, widgets, effects
}
```

`VibeMapAPI.get()` throws `IllegalStateException` when VibeMAP isn't loaded, so check first
if it's optional for you. Touch VibeMAP classes only after that check (for example in a separate
class), or a server without VibeMAP will fail to load your plugin.

### Ownership

Always use `forPlugin(this)`. Everything created through that view is **owned by your plugin**:
when your plugin disables (or reloads), all of its layers, markers, widgets and effects are
removed from the map automatically. You don't need cleanup code in `onDisable`.

### Threads and batching

Every method is **thread-safe**. Call it from the main thread, async tasks or your own
threads. Changes apply to an in-memory mirror immediately and are sent to the map in **one
batch per server tick**, so updating hundreds of markers in a loop is cheap. The mirror also
means nothing is lost while the map daemon restarts: VibeMAP replays everything when it comes
back.

### Builders and `update()`

Every object is built with a fluent builder and only takes effect when you call `update()`.
Calling `update()` again with the same id **replaces** the object, which is how you change
something:

```java
map.layer("shops").label("Shops").world("world").update();         // create
map.layer("shops").label("Shops (12)").world("world").update();    // rename, markers are kept
```

Builders validate input as you go and throw `IllegalArgumentException` (bad values) or
`IllegalStateException` (missing required parts) right where the mistake is.

### Coordinates and ids

- Positions are block coordinates `x` and `z` (`Pos.of(x, z)`), as `double`s. The map is top-down, so `y` isn't used.
- **Ids** are 1 to 128 characters. Layer ids, widget ids and effect ids must each be unique within their kind across all plugins, so prefix them with your plugin name, for example `"myshops:market"`. Marker ids only need to be unique within their layer.
- **Colours** are `#rrggbb` or `#rrggbbaa`.

## Layers and categories

A layer is a toggleable group of markers in one world. It shows in the map's Layers panel.

```java
MapLayer towns = map.layer("towny:towns")
    .label("Towns")
    .world("world")                 // or .world(bukkitWorld)
    .priority(20)                   // higher draws on top and lists first
    .defaultVisible(true)
    .category("capitals", "Capitals", c -> c.icon("castle"))
    .category("towns", "Towns", c -> c
        .icon("home")
        .child("small", "Villages", v -> v.defaultVisible(false)))
    .update();
```

- **Categories** form a tree inside the layer, and viewers can switch each one on and off. Markers reference a category by its path: `"towns/small"`. Category ids can't contain `/`.
- **`parent("other-layer")`** nests a layer under another layer of the same world. Removing the parent removes its children.
- **`towns.remove()`** removes the layer, its markers and its child layers.

## Markers

A `MapLayer` creates markers. Every marker kind shares the same styling methods.

```java
towns.point("spawn", 0, 0)
    .label("Spawn")                 // shown next to the pin and as the popup title
    .tooltip("The hub")             // shown on hover
    .category("capitals")
    .icon("star")
    .update();

towns.polygon("plot-12", Pos.of(0, 0), Pos.of(40, 0), Pos.of(40, 30), Pos.of(0, 30))
    .hole(Pos.of(10, 10), Pos.of(20, 10), Pos.of(20, 20))   // optional cut-outs
    .label("Plot 12")
    .fill("#34d562").fillOpacity(0.15f)
    .stroke("#34d562").strokeWidth(2).strokeOpacity(0.9f)
    .update();

towns.polyline("rail", Pos.of(0, 0), Pos.of(300, 40), Pos.of(600, 0))
    .stroke("#ffb224").strokeWidth(3).update();

towns.circle("blast", Pos.of(120, -40), 32).fill("#ff5c5c").fillOpacity(0.2f).update();
towns.rect("arena", Pos.of(-50, -50), Pos.of(50, 50)).stroke("#3ee6d8").update();

towns.removeMarker("blast");
```

| Styling | Meaning |
| --- | --- |
| `stroke`, `strokeWidth`, `strokeOpacity` | Outline colour, width in pixels, and opacity 0 to 1 |
| `fill`, `fillOpacity` | Area fill colour and opacity |
| `zIndex(n)` | Draw order within the layer |
| `minZoom(z)`, `maxZoom(z)` | Show only within a zoom range. Zoom is log2(pixels per block): 0 = 1 px per block, positive = zoomed in, negative = zoomed out |

**What viewers can click.** Points always win over lines, and lines over areas, so a marker
inside an area stays clickable. Among overlapping areas the smallest wins, so a plot inside a
town is reachable. Area and line popups open where the viewer clicked.

### Replacing a whole layer at once

When you sync from your own data (all claims, all shops), build the full set and replace it in
one operation. This is faster than many single updates and removes markers that no longer exist:

```java
List<MarkerBuilder> all = new ArrayList<>();
for (Shop s : shops) {
    all.add(layer.point("shop-" + s.id(), s.x(), s.z()).label(s.name()).icon("chest"));
}
layer.setMarkers(all);   // no update() on the builders
```

## Popups and rich text

A click opens a popup with the marker's label as the title, and its `popup` rich text (or its
tooltip) as the body. Rich text is a safe list of styled spans; links must be `http(s)`.

```java
towns.point("market", 210, -95)
    .label("Market")
    .popup(RichText.empty()
        .bold("Open").text(" until dusk").newline()
        .colored("12 stalls", "#ffb224").newline()
        .link("Prices", "https://example.com/market"))
    .update();
```

## Widgets

Widgets are small windows pinned to a screen corner or to a world position. They are built
from a fixed set of components, so every widget matches the map's look.

```java
map.widget("myplugin:server")
    .title("Server")
    .corner(Corner.BOTTOM_LEFT)
    .add(Component.keyValue("TPS", "20.0"))
    .add(Component.progress(0.62, "Memory", "#34d562"))
    .add(Component.divider())
    .add(Component.text(RichText.of("Paper 26.1 · ").bold("VibeMAP")))
    .update();

map.widget("myplugin:arena")
    .title("Arena")
    .anchorAt("world", Pos.of(0, 120))   // floats over that spot on the map
    .add(Component.list(List.of(RichText.of("Red team: 3"), RichText.of("Blue team: 2"))))
    .closable(false)
    .update();
```

| Component | Shows |
| --- | --- |
| `text(String or RichText)` | A paragraph |
| `keyValue(key, value)` | A label and a value on one row |
| `progress(0..1, label, colour)` | A bar |
| `icon(name, size)` | One of the [built-in icons](#icons) |
| `clock(world, ticks, ticking)` | Minecraft time of day with an animated dial |
| `weather(world, WeatherState)` | Clear, rain or thunder |
| `list(List<RichText>)` | A bulleted list |
| `divider()` | A separator |

Update a widget by calling `update()` again with the same id (for example every few seconds
from a repeating task). Viewers can collapse widgets, and close them unless `closable(false)`.
On phones, widgets start collapsed to a one-line chip.

Your widgets are shown by default. Server admins can hide any widget, yours included, in the map
editor's Widgets panel; a hidden widget keeps accepting updates and reappears as it is when shown
again. You don't need to handle this.

## Particle effects

Moving particles: **fields** (particles flow across an area along directions you supply),
**emitters** (particles spraying from a point) and **paths** (particles moving along a line).
Use them for wind, pollution, trade routes, traffic, magic or anything else that moves:

```java
map.path("trade:north", "world")
    .label("North trade route")
    .points(List.of(Pos.of(0, 0), Pos.of(400, -900)))
    .speed(16).spacing(60).bothWays(true)
    .color("#ffb224").size(4).trail(6).glow(true)
    .update();
```

See the [particle effects guide](EFFECTS.md) for all three kinds and their settings.

## Icons

Point markers, categories and icon components use built-in icon names. An unknown name falls
back to a pin.

`anchor` `banner` `bed` `bold` `box` `bridge` `cactus` `castle` `check` `chest` `chevron`
`circle` `clock` `cloud` `command` `compass` `copy` `crosshair` `drop` `edit` `eye` `fish`
`flag` `flame` `gate` `gem` `globe` `heart` `hole` `home` `info` `italic` `layers` `line`
`link` `list` `login` `logout` `map` `maximize` `measure` `minimap` `minus` `monitor` `moon`
`mountain` `move` `mushroom` `orbit` `palette` `pickaxe` `pin` `plus` `polygon` `portal` `rect`
`redo` `road` `ruler` `search` `settings` `shield` `sidebar` `skull` `snowflake` `sparkle`
`star` `sun` `sword` `target` `tent` `tower` `trash` `treasure` `tree` `undo` `users` `vertex`
`volcano` `waypoint` `wheat` `widgets` `wifi` `wind` `x` `zap`

The demo map shows many of them: <https://bladestech.github.io/VibeMAP/demo/>.

## Limits and validation

The map daemon enforces these limits and drops anything that breaks them, logging the reason
to the server console. The builders catch most of them earlier, as exceptions in your code:

| What | Limit |
| --- | --- |
| Any id | 1 to 128 characters |
| Points in one area or line | 100,000 |
| Polygon | At least 3 points per ring |
| Polyline | At least 2 points |
| Circle radius | Greater than 0 |
| Opacity, progress | 0 to 1 |
| Links | `http://` or `https://` only |
| Clock ticks | Wrapped into one day (0 to 23,999) |
| Effects | See the [effects guide](EFFECTS.md#wire-format) |

## A complete example

A small addon that shows every claim from a made-up `ClaimPlugin` and keeps the layer current:

```java
public final class ClaimsOnMap extends JavaPlugin implements Listener {
    private MapLayer layer;

    @Override
    public void onEnable() {
        if (getServer().getPluginManager().getPlugin("VibeMAP") == null) return;
        VibeMapAPI map = VibeMapAPI.get().forPlugin(this);
        layer = map.layer("claims-on-map:claims")
            .label("Claims")
            .world("world")
            .priority(15)
            .category("player", "Player claims", c -> c.icon("shield"))
            .category("admin", "Admin claims", c -> c.icon("castle"))
            .update();
        syncAll();
        getServer().getPluginManager().registerEvents(this, this);
    }

    private void syncAll() {
        List<MarkerBuilder> markers = new ArrayList<>();
        for (Claim c : ClaimPlugin.claims("world")) {
            String color = c.isAdmin() ? "#ff5c5c" : "#34d562";
            markers.add(layer.rect("claim-" + c.id(), Pos.of(c.minX(), c.minZ()), Pos.of(c.maxX() + 1, c.maxZ() + 1))
                .category(c.isAdmin() ? "admin" : "player")
                .label(c.ownerName() + "'s claim")
                .popup(RichText.empty()
                    .bold("Owner: ").text(c.ownerName()).newline()
                    .bold("Trusted: ").text(String.join(", ", c.trustedNames())).newline()
                    .bold("Size: ").text(c.area() + " blocks"))
                .fill(color).fillOpacity(0.12f)
                .stroke(color).strokeWidth(2));
        }
        layer.setMarkers(markers);
    }

    @EventHandler
    public void onClaimChanged(ClaimChangedEvent e) {
        syncAll(); // cheap: one replace per change, sent once per tick
    }
}
```

Questions or missing features: open an issue on [GitHub](https://github.com/bladestech/VibeMAP/issues).
