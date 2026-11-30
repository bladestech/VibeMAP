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
 * Brigadier tree for {@code /vibemap}. Every subcommand needs the {@code vibemap.admin} permission.
 * Logic lives in {@link VibeMapPlugin}; this class only declares syntax and tab completion.
 */
final class CommandHandler {

    /** Permission required for every subcommand. */
    static final String PERMISSION = "vibemap.admin";

    private final VibeMapPlugin plugin;

    CommandHandler(VibeMapPlugin plugin) {
        this.plugin = plugin;
    }

    /** @return a fresh command tree for this registration pass */
    LiteralCommandNode<CommandSourceStack> build() {
        return Commands.literal("vibemap")
                .requires(src -> src.getSender().hasPermission(PERMISSION))
                .executes(ctx -> {
                    ctx.getSource().getSender().sendMessage(
                            "/vibemap render <world> [radius] | status | pause | resume | reload");
                    return Command.SINGLE_SUCCESS;
                })
                .then(Commands.literal("render")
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
                .then(Commands.literal("status").executes(ctx -> {
                    plugin.commandStatus(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("pause").executes(ctx -> {
                    plugin.commandPause(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("resume").executes(ctx -> {
                    plugin.commandResume(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .then(Commands.literal("reload").executes(ctx -> {
                    plugin.commandReload(ctx.getSource().getSender());
                    return Command.SINGLE_SUCCESS;
                }))
                .build();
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
