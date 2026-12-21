package com.xgrass.chat.ui

import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.PaletteId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeTransitionTest {
    private val light = AppearanceState(theme = "light", palette = PaletteId.Neutral)

    @Test
    fun resolveDarkUsesPreferenceAndSystemDark() {
        assertTrue(resolveDark("dark", systemDark = false))
        assertFalse(resolveDark("light", systemDark = true))
        assertTrue(resolveDark("system", systemDark = true))
        assertFalse(resolveDark("system", systemDark = false))
        assertTrue(resolveDark("unknown", systemDark = true))
        assertFalse(resolveDark("unknown", systemDark = false))
    }

    @Test
    fun duplicateThemeAndPaletteSelectionsAreIgnored() {
        val theme = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "theme",
            value = "light",
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Ignore, theme.action)
        assertNull(theme.targetLook)

        val palette = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "palette",
            value = PaletteId.Neutral.wire,
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Ignore, palette.action)
        assertNull(palette.targetLook)
    }

    @Test
    fun sameResolvedLookOnlyUpdatesPreference() {
        val follow = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "theme",
            value = "system",
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.PreferenceOnly, follow.action)
        assertNull(follow.targetLook)
        assertEquals("system", follow.nextState.theme)

        val pinned = decideSelection(
            committed = light.copy(theme = "system"),
            pending = emptyMap(),
            field = "theme",
            value = "light",
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.PreferenceOnly, pinned.action)
        assertNull(pinned.targetLook)
        assertEquals("light", pinned.nextState.theme)
    }

    @Test
    fun themeAndPaletteChangesRevealNewLook() {
        val dark = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "theme",
            value = "dark",
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Reveal, dark.action)
        assertEquals(Look(dark = true, palette = PaletteId.Neutral), dark.targetLook)

        val warm = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "palette",
            value = PaletteId.Warm.wire,
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Reveal, warm.action)
        assertEquals(Look(dark = false, palette = PaletteId.Warm), warm.targetLook)

        val followDark = decideSelection(
            committed = light.copy(theme = "system"),
            pending = emptyMap(),
            field = "theme",
            value = "dark",
            systemDark = true,
            canAnimate = true,
        )
        assertEquals(SelectionAction.PreferenceOnly, followDark.action)
    }

    @Test
    fun pendingConflictMakesReverseSelectionRealAndKeepsBothFields() {
        val pendingTheme = mapOf("theme" to "dark")
        val reverse = decideSelection(
            committed = light,
            pending = pendingTheme,
            field = "theme",
            value = "light",
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Reveal, reverse.action)
        assertEquals(Look(dark = false, palette = PaletteId.Neutral), reverse.targetLook)

        val merged = mergePendingSelection(
            mergePendingSelection(emptyMap(), "theme", "dark"),
            "palette",
            PaletteId.Warm.wire,
        )
        assertEquals(mapOf("theme" to "dark", "palette" to PaletteId.Warm.wire), merged)
        assertEquals(
            AppearanceState(theme = "dark", palette = PaletteId.Warm),
            effectiveAppearance(light, merged),
        )

        val duplicatePalette = decideSelection(
            committed = light,
            pending = merged,
            field = "palette",
            value = PaletteId.Warm.wire,
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Ignore, duplicatePalette.action)

        val nextPalette = decideSelection(
            committed = light,
            pending = merged,
            field = "palette",
            value = PaletteId.Forest.wire,
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.Reveal, nextPalette.action)
        assertEquals(Look(dark = true, palette = PaletteId.Forest), nextPalette.targetLook)

        val reversedField = mergePendingSelection(merged, "theme", "light")
        assertEquals(2, reversedField.size)
        assertEquals("light", reversedField["theme"])
        assertEquals(PaletteId.Warm.wire, reversedField["palette"])
    }

    @Test
    fun nonVisualAndDisabledAnimationSelectionsApplyDirectly() {
        val locale = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "locale",
            value = "en",
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.PreferenceOnly, locale.action)

        val fontSize = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "fontSize",
            value = 18,
            systemDark = false,
            canAnimate = true,
        )
        assertEquals(SelectionAction.PreferenceOnly, fontSize.action)
        assertEquals(18, fontSize.nextState.fontSize)

        val direct = decideSelection(
            committed = light,
            pending = emptyMap(),
            field = "theme",
            value = "dark",
            systemDark = false,
            canAnimate = false,
        )
        assertEquals(SelectionAction.ApplyDirect, direct.action)
        assertNull(direct.targetLook)
        assertEquals("dark", direct.nextState.theme)
    }

    @Test
    fun farthestCornerRadiusCoversCenterCornerAndOffCenter() {
        assertEquals(111.803f, farthestCornerRadius(100f, 50f, 200f, 100f), 0.01f)
        assertEquals(223.607f, farthestCornerRadius(0f, 0f, 200f, 100f), 0.01f)
        assertEquals(223.607f, farthestCornerRadius(200f, 100f, 200f, 100f), 0.01f)
        assertEquals(187.883f, farthestCornerRadius(30f, 80f, 200f, 100f), 0.01f)
    }

    @Test
    fun normalizeHostBoundsRoundsToPixels() {
        val bounds = HostBounds(RevealPoint(20.4f, 99.6f), RevealSize(400.2f, 799.8f))
        assertEquals(HostBounds(RevealPoint(20f, 100f), RevealSize(400f, 800f)), normalizeHostBounds(bounds))
        assertEquals(normalizeHostBounds(bounds), normalizeHostBounds(HostBounds(RevealPoint(20.4f, 99.6f), RevealSize(400.2f, 799.8f))))
    }

    @Test
    fun hostLocalOriginSubtractsHostOriginAndFallsBackToCenter() {
        val hostOrigin = RevealPoint(20f, 100f)
        val hostSize = RevealSize(400f, 800f)
        assertEquals(
            RevealPoint(120f, 40f),
            hostLocalOrigin(RevealPoint(140f, 140f), hostOrigin, hostSize),
        )
        assertEquals(
            RevealPoint(200f, 400f),
            hostLocalOrigin(null, hostOrigin, hostSize),
        )
        assertEquals(
            RevealPoint(400f, 800f),
            hostLocalOrigin(RevealPoint(999f, 999f), hostOrigin, hostSize),
        )
    }

    @Test
    fun timeoutThenLateSuccessDoesNotWriteTwiceOrAllocateAnotherCapture() {
        val tracker = RevealRequestTracker()
        var writes = 0

        val first = tracker.startCapture()
        assertNotNull(first)
        assertTrue(tracker.timeoutCapture(first!!))
        // Timeout falls back to one direct commit.
        writes += 1

        // The timed-out physical capture still occupies the only capture slot.
        assertNull(tracker.startCapture())

        // A late callback is discarded and must not trigger another commit.
        assertFalse(tracker.onCaptureCallback(first))
        assertFalse(tracker.publishOverlay(first))
        assertEquals(1, writes)
        assertNull(tracker.overlayId)

        val second = tracker.startCapture()
        assertNotNull(second)
        assertNotEquals(first, second)
    }

    @Test
    fun canceledCaptureCannotPublishLateFrame() {
        val tracker = RevealRequestTracker()
        val id = tracker.startCapture()!!
        tracker.cancelCapture()
        assertNull(tracker.startCapture())
        assertFalse(tracker.onCaptureCallback(id))
        assertFalse(tracker.publishOverlay(id))
        assertNull(tracker.overlayId)
        assertNotNull(tracker.startCapture())
    }

    @Test
    fun oldOverlayCleanupDoesNotClearNewOverlay() {
        val tracker = RevealRequestTracker()
        val first = tracker.startCapture()!!
        assertTrue(tracker.onCaptureCallback(first))
        assertTrue(tracker.publishOverlay(first))
        assertEquals(first, tracker.overlayId)

        val second = tracker.startCapture()!!
        assertTrue(tracker.onCaptureCallback(second))
        assertTrue(tracker.publishOverlay(second))
        assertEquals(second, tracker.overlayId)

        assertFalse(tracker.finishOverlay(first))
        assertEquals(second, tracker.overlayId)
        assertTrue(tracker.finishOverlay(second))
        assertNull(tracker.overlayId)
    }
}
