package dev.vibemap;

import com.mojang.brigadier.Command;
import com.mojang.brigadier.arguments.IntegerArgumentType;
import com.mojang.brigadier.arguments.StringArgumentType;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.suggestion.SuggestionsBuilder;
import com.mojang.brigadier.tree.LiteralCommandNode;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.Commands;
import java.util.concurrent.CompletableFuture;

/**
 * Brigadier tree for {@code /vibemap}. Admin subcommands need {@code vibemap.admin}. {@code editor}
 * needs {@code vibemap.editor} and is open to players only. Logic lives in {@link VibeMapPlugin};
 * this class only declares syntax, permissions and tab completion.
 */
final class CommandHandler {

    /** Permission required for the admin subcommands. */
    static final String PERMISSION = "vibemap.admin";
    /** Permission required for {@code /vibemap editor}. */
    static final String EDITOR_PERMISSION = "vibemap.editor";

    private final VibeMapPlugin plugin;

    CommandHandler(VibeMapPlugin plugin) {
        this.plugin = plugin;
    }

    /** @return a fresh command tree for this registration pass */
    LiteralCommandNode<CommandSourceStack> build() {
        return Commands.literal("vibemap")
                // The root is visible to anyone with either permission; each subcommand checks its own.
                .requires(src -> isAdmin(src) || canEdit(src))
                .executes(ctx -> {
                    ctx.getSource().getSender().sendMessage(
                            "/vibemap render <world> [radius] | status | pause | resume | reload | editor [name]");
                    return Command.SINGLE_SUCCESS;
                })
                .then(Commands.literal("render").requires(this::isAdmin)
                        .then(Commands.argument("world", StringArgumentType.word())
                                .suggests(this::suggestWorlds)
                                .executes(ctx -> {
                                    plugin.commandRender(ctx.getSource().getSender(),
                                            StringArgumentType.getString(ctx, "world"), null);
                                    return Command.SINGLE_SUCCESS;
                                })
                                .then(Commands.argument("radius", IntegerArgumentType.integer(1, 1_000_000))
                                        .executes(ctx -> {
                                            plugin.commandRender(ctx.getSource().getSender(),
                                                    StringArgumentType.getString(ctx, "world"),
                                                    IntegerArgumentType.getInteger(ctx, "radius"));
                                            return Command.SINGLE_SUCCESS;
                                        }))))
                .then(Commands.literal("status").requires(this::isAdmin).executes(ctx -> {
                    plugin.commandStatus(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("pause").requires(this::isAdmin).executes(ctx -> {
                    plugin.commandPause(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("resume").requires(this::isAdmin).executes(ctx -> {
                    plugin.commandResume(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("reload").requires(this::isAdmin).executes(ctx -> {
                    plugin.commandReload(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("editor").requires(this::canEdit)
                        .executes(ctx -> {
                            plugin.commandEditor(ctx.getSource().getSender(), null);
                            return Command.SINGLE_SUCCESS;
                        })
                        .then(Commands.argument("name", StringArgumentType.word())
                                .executes(ctx -> {
                                    plugin.commandEditor(ctx.getSource().getSender(),
                                            StringArgumentType.getString(ctx, "name"));
                                    return Command.SINGLE_SUCCESS;
                                })))
                .build();
    }

    private boolean isAdmin(CommandSourceStack src) {
        return src.getSender().hasPermission(PERMISSION);
    }

    private boolean canEdit(CommandSourceStack src) {
        return src.getSender().hasPermission(EDITOR_PERMISSION);
    }

    private CompletableFuture<Suggestions> suggestWorlds(CommandContext<CommandSourceStack> ctx,
                                                         SuggestionsBuilder builder) {
        for (String name : plugin.enabledWorldNames()) {
            if (name.startsWith(builder.getRemainingLowerCase())) {
                builder.suggest(name);
            }
        }
        return builder.buildFuture();
    }
}
