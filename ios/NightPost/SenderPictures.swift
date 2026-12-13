// Sender pictures, as on the desktop: a person's photo from the iPhone's
// Contacts, else the company's logo, else the coloured letter.
//
// Logos come from the core (`Mail.senderLogo`: the sender's BIMI logo or
// website icon, fetched from their own domain and cached for a month).
// Contacts are read only if NightPost already has access (the composer
// asks, the first time you type an address); a picture never prompts.
// Photos stay on the phone.

import Contacts
import SwiftUI
import UIKit

/// A picture for the avatar circle.
struct SenderPicture: Sendable {
    let image: UIImage
    /// Fills the circle (a photo or a BIMI logo). Otherwise it's a site
    /// icon, drawn smaller on a white disc.
    let fill: Bool
}

actor SenderPictures {
    static let shared = SenderPictures()

    /// Settings → Appearance → "Show sender photos and logos", on unless
    /// turned off (as on the desktop).
    static let enabledKey = "senderPictures"

    /// Answers so far, a miss included, so each address is looked up once
    /// a run. The core caches logos on disk between runs.
    private var found: [String: SenderPicture?] = [:]
    private var pending: [String: Task<SenderPicture?, Never>] = [:]
    /// Contact photos by lower-case address, read once.
    private var photos: [String: Data]?
    /// At most this many logo lookups at once, as on the desktop, so a
    /// screenful of new senders doesn't flood the network.
    private var running = 0
    private var waiting: [CheckedContinuation<Void, Never>] = []

    /// The picture for `email`, or nil for the letter. `mail` is nil in
    /// the demo, which never touches the network.
    func picture(_ email: String, mail: Mail?) async -> SenderPicture? {
        let key = email.lowercased()
        guard !key.isEmpty else { return nil }
        if let hit = found[key] { return hit }
        if let task = pending[key] { return await task.value }
        let task = Task { await look(key, mail: mail) }
        pending[key] = task
        let pic = await task.value
        found.updateValue(pic, forKey: key)
        pending[key] = nil
        return pic
    }

    private func look(_ email: String, mail: Mail?) async -> SenderPicture? {
        if ProcessInfo.processInfo.arguments.contains("-demologos") {
            return Self.testPicture
        }
        if let data = contactPhotos()[email], let image = UIImage(data: data) {
            return SenderPicture(image: image, fill: true)
        }
        guard let mail else { return nil }
        await slot()
        defer { free() }
        let logo = try? await background { mail.senderLogo(email: email) }
        guard let logo = logo ?? nil, let image = UIImage(data: logo.png) else { return nil }
        return SenderPicture(image: image, fill: logo.fill)
    }

    private func slot() async {
        if running < 4 {
            running += 1
            return
        }
        await withCheckedContinuation { waiting.append($0) }
    }

    private func free() {
        if waiting.isEmpty {
            running -= 1
        } else {
            waiting.removeFirst().resume()
        }
    }

    private func contactPhotos() -> [String: Data] {
        if let photos { return photos }
        var out: [String: Data] = [:]
        let status = CNContactStore.authorizationStatus(for: .contacts)
        // Never ask here: the composer asks, when there's a reason to.
        var allowed = status == .authorized
        if #available(iOS 18, *) { allowed = allowed || status == .limited }
        guard allowed else { return out }
        let keys: [CNKeyDescriptor] = [CNContactEmailAddressesKey as CNKeyDescriptor, CNContactThumbnailImageDataKey as CNKeyDescriptor]
        let request = CNContactFetchRequest(keysToFetch: keys)
        try? CNContactStore().enumerateContacts(with: request) { c, _ in
            guard let data = c.thumbnailImageData else { return }
            for e in c.emailAddresses {
                out[(e.value as String).lowercased()] = data
            }
        }
        photos = out
        return out
    }

    /// What `-demologos` draws for every sender in the UI tests: a solid
    /// orange square, which no initials circle uses.
    private static let testPicture: SenderPicture = {
        let image = UIGraphicsImageRenderer(size: CGSize(width: 96, height: 96)).image { ctx in
            UIColor(red: 1, green: 0.5, blue: 0, alpha: 1).setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 96, height: 96))
        }
        return SenderPicture(image: image, fill: true)
    }()
}
