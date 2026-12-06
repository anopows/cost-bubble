import AppKit
import ApplicationServices

enum RowPart { case title, tokens, price }
enum SessionOrder: String { case decay = "Decay", cost = "Cost", recent = "Recent" }

struct RowTarget: Equatable {
    let part: RowPart
    let revision: Int
    let chat: RecentChat
}

final class HUDPanel: NSPanel {
    var onZoomStep: ((Int) -> Void)?
    var onZoomReset: (() -> Void)?
    var onEscape: (() -> Void)?

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.keyCode == 53 {
            onEscape?()
            return true
        }
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if mods.contains(.command), let chars = event.charactersIgnoringModifiers {
            switch chars {
            case "+", "=":
                onZoomStep?(1)
                return true
            case "-", "_":
                onZoomStep?(-1)
                return true
            case "0":
                onZoomReset?()
                return true
            default:
                break
            }
        }
        return super.performKeyEquivalent(with: event)
    }
}

final class HoverVisualEffectView: NSVisualEffectView {
    var hoverChanged: (() -> Void)?
    private var tracking: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) { hoverChanged?() }
    override func mouseExited(with event: NSEvent) { hoverChanged?() }
}

final class DragSurface: NSVisualEffectView {
    let scrim = NSView()
    var moveTo: ((CGPoint) -> Void)?
    var resizeToWidth: ((CGFloat, CGFloat) -> Void)?
    var pillOrigin = CGPoint.zero
    var zoom: CGFloat = 1
    var rowAt: ((CGPoint) -> RowTarget?)?
    var openRow: ((RowTarget) -> Void)?
    var zoomBy: ((Int) -> Void)?
    var hoverChanged: (() -> Void)?

    private var pressed: RowTarget?
    private var start = CGPoint.zero
    private var magnificationDelta: CGFloat = 0
    private var grabOffset: CGPoint?
    private var tracking: NSTrackingArea?
    private(set) var dragging = false
    private(set) var resizingLeft = false
    private var resizeStartWidth: CGFloat = 336
    private var resizeStartRightEdge: CGFloat = 0
    private var resizeStartCursorX: CGFloat = 0
    private(set) var expandedGlass = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        scrim.wantsLayer = true
        scrim.autoresizingMask = [.width, .height]
        scrim.frame = bounds
        addSubview(scrim)
        setGlassStyle(expanded: false)
    }
    required init?(coder: NSCoder) { nil }

    func setGlassStyle(expanded: Bool) {
        expandedGlass = expanded
        let alpha: CGFloat = expanded ? 0.74 : 0.42
        scrim.layer?.backgroundColor = NSColor(srgbRed: 0.075, green: 0.082, blue: 0.11, alpha: alpha).cgColor
        layer?.borderColor = NSColor.white.withAlphaComponent(expanded ? 0.24 : 0.16).cgColor
    }

    override func layout() {
        super.layout()
        scrim.frame = bounds
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        addCursorRect(NSRect(x: 0, y: 0, width: 7, height: bounds.height), cursor: .resizeLeftRight)
    }

    override func magnify(with event: NSEvent) {
        if event.phase == .began { magnificationDelta = 0 }
        magnificationDelta += event.magnification
        if abs(magnificationDelta) >= 0.10 {
            zoomBy?(magnificationDelta > 0 ? 1 : -1)
            magnificationDelta = 0
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) { hoverChanged?() }
    override func mouseExited(with event: NSEvent) { hoverChanged?() }

    // The labels fill most of the pill. The left 7pt edge resizes width; the rest is one drag/click target.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard bounds.contains(point) else { return nil }
        if point.x <= 7 { return self }
        guard let hit = super.hitTest(point) else { return nil }
        if let button = hit as? NSButton { return button }
        return self
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        let cursor = NSEvent.mouseLocation
        let local = convert(event.locationInWindow, from: nil)
        if local.x <= 7 {
            resizingLeft = true
            pressed = nil
            grabOffset = nil
            resizeStartWidth = bounds.width / max(zoom, 0.5)
            resizeStartRightEdge = (window?.frame.maxX ?? (pillOrigin.x + bounds.width))
            resizeStartCursorX = cursor.x
            return
        }
        resizingLeft = false
        pressed = rowAt?(local)
        start = cursor
        grabOffset = CGPoint(x: cursor.x - pillOrigin.x, y: cursor.y - pillOrigin.y)
    }

    override func mouseDragged(with event: NSEvent) {
        let cursor = NSEvent.mouseLocation
        if resizingLeft {
            let delta = (resizeStartCursorX - cursor.x) / max(zoom, 0.5)
            let next = min(520, max(240, (resizeStartWidth + delta).rounded()))
            resizeToWidth?(next, resizeStartRightEdge)
            return
        }
        guard let grabOffset else { return }
        guard dragging || hypot(cursor.x - start.x, cursor.y - start.y) >= 4 else { return }
        dragging = true
        pressed = nil
        hoverChanged?()
        moveTo?(CGPoint(x: cursor.x - grabOffset.x, y: cursor.y - grabOffset.y))
    }

    override func mouseUp(with event: NSEvent) {
        if resizingLeft {
            resizingLeft = false
            window?.invalidateCursorRects(for: self)
            hoverChanged?()
            return
        }
        let released = rowAt?(convert(event.locationInWindow, from: nil))
        if !dragging, let pressed, released == pressed { openRow?(pressed) }
        pressed = nil
        grabOffset = nil
        dragging = false
        hoverChanged?()
    }
}
