package dev.nercone.typefacedroplet.config

import dev.nercone.typefacedroplet.engine.FaceStyle

/** A generic family that the recommended configuration replaces, through the role of the same name. */
enum class Category(val role: String) {
    SANS("sans"),
    SERIF("serif"),
    MONO("mono"),
}

/** A place for one font: a category in one style. The engine names it `sans`, `sans-italic`, `serif`, ... */
data class Slot(val category: Category, val style: FaceStyle) {
    /** The name of the slot on the command line of the engine (`typeface-droplet select`). */
    val argument: String get() = category.role + if (style == FaceStyle.ITALIC) "-italic" else ""

    companion object {
        val ALL: List<Slot> = Category.entries.flatMap { category -> FaceStyle.entries.map { style -> Slot(category, style) } }

        /** The slot named `argument`, or `null` for a name of no slot. */
        fun of(argument: String): Slot? = ALL.firstOrNull { it.argument == argument }
    }
}

/**
 * The fonts chosen for the slots, by font id. The engine derives it from the configuration
 * (`WorkspaceReport.selection`), and composes the configuration from it when a font is chosen.
 */
data class Selection(val fonts: Map<Slot, String> = emptyMap()) {
    fun font(slot: Slot): String? = fonts[slot]

    companion object {
        /** The selection the engine reports, by slot name; names of slots this version does not know are left out. */
        fun of(reported: Map<String, String>): Selection = Selection(reported.mapNotNull { (name, id) -> Slot.of(name)?.let { it to id } }.toMap())
    }
}
