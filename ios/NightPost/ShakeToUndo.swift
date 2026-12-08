// Shake to undo: shaking the phone offers to take back the last move
// (archive, Trash, spam, a folder), as Apple's Mail does.
//
// MailModel registers each move with the window's UndoManager, which also
// gives ⌘Z on a keyboard. iOS's own shake alert only appears when something
// such as a text field has focus, and nothing in the inbox does, so the
// window reports shakes itself and RootView asks.

import SwiftUI
import UIKit

extension Notification.Name {
    /// The phone was shaken (posted by every window).
    static let deviceShaken = Notification.Name("NightPostDeviceShaken")
}

extension UIWindow {
    // UIWindow is in the responder chain whatever has focus, so it hears
    // every shake. iOS's built-in handling is skipped for shakes: where it
    // would act (a text field with focus) it uses this same undo stack, and
    // both at once would show two alerts.
    override open func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        if motion == .motionShake {
            NotificationCenter.default.post(name: .deviceShaken, object: self)
        } else {
            super.motionEnded(motion, with: event)
        }
    }
}

/// On a shake, asks whether to undo the last thing on the window's undo
/// stack ("Undo Move to Trash"), with Cancel and Undo, as iOS does.
struct ShakeToUndo: ViewModifier {
    @Environment(\.undoManager) private var undoManager
    @State private var offer: String?

    func body(content: Content) -> some View {
        content
            .onReceive(NotificationCenter.default.publisher(for: .deviceShaken)) { _ in
                guard let undoManager, undoManager.canUndo else { return }
                offer = undoManager.undoMenuItemTitle
            }
            .alert(offer ?? "", isPresented: Binding(get: { offer != nil }, set: { if !$0 { offer = nil } })) {
                Button("Cancel", role: .cancel) {}
                Button("Undo") { undoManager?.undo() }
            }
    }
}

extension View {
    /// Shaking the phone offers to undo the last move.
    func shakeToUndo() -> some View {
        modifier(ShakeToUndo())
    }
}
