import AppKit
import ApplicationServices

enum RowPart { case title, tokens, price }
enum SessionOrder: String { case recent = "Recent", cost = "Cost", activity = "Activity" }

struct RowTarget: Equatable {
    let part: RowPart
    let revision: Int
    let chat: RecentChat
}

final class DragSurface: NSVisualEffectView {
    var moveTo: ((CGPoint) -> Void)?
    var pillOrigin = CGPoint.zero
    var rowAt: ((CGPoint) -> RowTarget?)?
    var openRow: ((RowTarget) -> Void)?
    var zoomBy: ((Int) -> Void)?
    private var pressed: RowTarget?
    private var start = CGPoint.zero
    private var magnificationDelta: CGFloat = 0
    override func magnify(with event: NSEvent) {
        if event.phase == .began { magnificationDelta = 0 }
        magnificationDelta += event.magnification
        if abs(magnificationDelta) >= 0.10 {
            zoomBy?(magnificationDelta > 0 ? 1 : -1)
            magnificationDelta = 0
        }
    }
    private var grabOffset: CGPoint?
    private var tracking: NSTrackingArea?
    private(set) var dragging = false
    var hoverChanged: (() -> Void)?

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

    // The labels fill most of the pill. The whole row is one drag target.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        if let button = hit as? NSButton { return button }
        return self
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        let cursor = NSEvent.mouseLocation
        pressed = rowAt?(convert(event.locationInWindow, from: nil))
        start = cursor
        grabOffset = CGPoint(x: cursor.x - pillOrigin.x, y: cursor.y - pillOrigin.y)
    }

    override func mouseDragged(with event: NSEvent) {
        guard let grabOffset else { return }
        let cursor = NSEvent.mouseLocation
        guard dragging || hypot(cursor.x-start.x, cursor.y-start.y) >= 4 else { return }
        dragging = true
        pressed = nil
        hoverChanged?()
        moveTo?(CGPoint(x: cursor.x - grabOffset.x, y: cursor.y - grabOffset.y))
    }

    override func mouseUp(with event: NSEvent) {
        let released = rowAt?(convert(event.locationInWindow, from: nil))
        if !dragging, let pressed, released == pressed { openRow?(pressed) }
        pressed = nil
        grabOffset = nil
        dragging = false
        hoverChanged?()
    }
}
