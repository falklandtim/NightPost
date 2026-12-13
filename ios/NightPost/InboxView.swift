// The message list: every account together (or one account's folder,
// picked in Folders), with swipes chosen as on the desktop (Swipes.swift),
// pull to refresh and search. Over an Inbox, the tabs
// (TabStrip); pinned conversations in a section that can be hidden; press
// and hold a conversation to move or label it (MoveSheet).

import SwiftUI

struct InboxView: View {
    @Environment(MailModel.self) private var model
    @Environment(\.colorScheme) private var colorScheme
    @State private var snoozing: ThreadRow?
    @State private var settingsOpen = false
    @State private var foldersOpen = false
    @State private var debugAdd = false
    @State private var moving: ThreadRow?
    /// The conversation whose More swipe is showing its actions.
    @State private var more: ThreadRow?
    @AppStorage(SwipeSide.leftKey) private var swipeLeft = SwipeSide.leftDefault.saved
    @AppStorage(SwipeSide.rightKey) private var swipeRight = SwipeSide.rightDefault.saved
    /// Kept on this phone, like the desktop's Hide on each computer.
    @AppStorage("hidePinned") private var hidePinned = false

    var body: some View {
        @Bindable var model = model
        List {
            // The tabs are the list's first row, so they scroll away with
            // it. Pinned over the list in a bar (safeAreaBar), iOS 26 now and
            // then put the bar behind the list, under a frosted layer over
            // the title, the tabs and the first rows: on every first sync,
            // when the tabs arrived after the list, and on coming back to
            // the Inbox.
            if model.tabsShown && !model.tabs.isEmpty {
                TabStrip()
                    .listRowInsets(EdgeInsets())
                    .listRowSeparator(.hidden)
            }
            if !pinned.isEmpty {
                Section {
                    if !hidePinned {
                        ForEach(pinned, id: \.self) { t in row(t) }
                    }
                } header: {
                    PinnedHeader(count: pinned.count, hidden: $hidePinned)
                }
            }
            Section {
                ForEach(unpinned, id: \.self) { t in row(t) }
            }
            if !fromServer.isEmpty {
                Section {
                    ForEach(fromServer, id: \.self) { t in row(t) }
                } header: {
                    Text("From the server")
                }
            }
            if let line = model.serverLine {
                HStack(spacing: 8) {
                    if model.serverAsking { ProgressView() }
                    Text(line)
                }
                .font(.footnote)
                .foregroundStyle(.secondary)
                .listRowSeparator(.hidden)
                .accessibilityIdentifier("serverLine")
            }
        }
        .listStyle(.plain)
        .overlay {
            // Not "No Results" while the servers may still find some.
            if model.rows.isEmpty && model.started && !model.serverAsking {
                EmptyListView(mailbox: model.mailbox, inFolder: model.folder != nil, inTab: model.tabsShown && model.tab != nil, searching: !model.search.isEmpty)
            }
        }
        .navigationTitle(model.title)
        .navigationDestination(for: ThreadRow.self) { t in
            ThreadView(row: t)
        }
        .searchable(text: $model.search, prompt: model.folder == nil ? "Search all mail" : "Search \(model.title)")
        .onSubmit(of: .search) { Task { await model.reload() } }
        .onChange(of: model.search) { _, new in
            model.searchEdited()
            if new.isEmpty { Task { await model.reload() } }
        }
        // Search as you type, once typing pauses: a newer letter cancels
        // this task (and its waits) and starts another. The servers are
        // asked after a longer pause: each ask is a round trip to every
        // account's server, so not for every half-typed word.
        .task(id: model.search) {
            guard !model.search.isEmpty, (try? await Task.sleep(for: .milliseconds(150))) != nil else { return }
            await model.reload()
            guard (try? await Task.sleep(for: .milliseconds(750))) != nil else { return }
            await model.searchServer()
        }
        .refreshable { await model.sync() }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Menu {
                    // Picking a list leaves any folder; the selection shows
                    // only while no folder is open.
                    Picker("Mailbox", selection: Binding(get: { model.folder == nil ? model.mailbox : nil }, set: { m in
                        guard let m else { return }
                        model.mailbox = m
                        if model.folder != nil { Task { await model.open(nil) } }
                    })) {
                        ForEach(Mailbox.shown, id: \.self) { m in
                            Label(m.title(unified: model.unified), systemImage: m.icon).tag(Optional(m))
                        }
                    }
                    Divider()
                    Button { foldersOpen = true } label: { Label("Folders", systemImage: "folder") }
                    Button { settingsOpen = true } label: { Label("Settings", systemImage: "gearshape") }
                } label: {
                    Image(systemName: "line.3.horizontal")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                HStack {
                    if model.syncing {
                        ProgressView()
                        if let s = model.syncStatus, s.total > 1 {
                            // Folder 84 of 110: a long first sync shows it's moving.
                            Text("\(min(s.done + 1, s.total))/\(s.total)")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                                .accessibilityLabel("Syncing folder \(min(s.done + 1, s.total)) of \(s.total)")
                        }
                    }
                    Button { model.newMessage() } label: { Image(systemName: "square.and.pencil") }
                        .accessibilityLabel("New Message")
                }
            }
        }
        .onChange(of: model.mailbox) { Task { await model.reload() } }
        .sheet(item: $snoozing) { t in
            SnoozeSheet { date in
                snoozing = nil
                Task { await model.snooze(t, until: date) }
            }
            .presentationDetents([.medium])
        }
        .sheet(item: $moving) { t in
            MoveSheet(row: t)
        }
        .sheet(item: $more) { t in
            RowActionsSheet(row: t)
                .presentationDetents([.medium])
        }
        .sheet(isPresented: $settingsOpen) {
            SettingsView()
        }
        .sheet(isPresented: $foldersOpen) {
            FoldersView()
        }
        .navigationDestination(item: $debugOpen) { ThreadView(row: $0) }
        .sheet(isPresented: $debugAdd) { AddAccountView() }
        .onChange(of: model.rows.count) { debugShow() }
        .task { debugShow() }
    }

    /// Pinned conversations get a section of their own, which can be
    /// hidden, as on the desktop; not in Snoozed, which sorts by wake time.
    /// A search lists best matches first, so pinned ones don't go on top.
    private var pinned: [ThreadRow] {
        (model.mailbox == .snoozed && model.folder == nil) || !model.search.isEmpty ? [] : model.rows.filter(\.pinned)
    }

    private var unpinned: [ThreadRow] {
        let here = model.serverFound.isEmpty ? model.rows : model.rows.filter { !isFromServer($0) }
        return pinned.isEmpty ? here : here.filter { !$0.pinned }
    }

    /// What the mail servers found for the search, after the rest.
    private var fromServer: [ThreadRow] {
        model.serverFound.isEmpty ? [] : model.rows.filter(isFromServer)
    }

    private func isFromServer(_ t: ThreadRow) -> Bool {
        model.serverFound.contains(ThreadRef(accountId: t.accountId, threadKey: t.threadKey))
    }

    private func row(_ t: ThreadRow) -> some View {
        Group {
            if isDrafts {
                // A draft opens in the composer, to carry on writing.
                Button { Task { await model.openDraft(t) } } label: {
                    ThreadRowView(row: t, account: model.account(t.accountId), showAccount: model.accounts.count > 1)
                }
                .buttonStyle(.plain)
            } else {
                NavigationLink(value: t) {
                    ThreadRowView(row: t, account: model.account(t.accountId), showAccount: model.accounts.count > 1)
                }
            }
        }
        // A row dragged right shows the leading side; dragged left, the
        // trailing one. The first button is the full swipe.
        .swipeActions(edge: .leading, allowsFullSwipe: true) { swipes(swipeRight, SwipeSide.rightDefault, t) }
        .swipeActions(edge: .trailing, allowsFullSwipe: true) { swipes(swipeLeft, SwipeSide.leftDefault, t) }
        .contextMenu {
            if !isDrafts { rowMenu(t) }
        }
        .listRowBackground(rowWash(t))
    }

    /// Pinned rows are violet (deeper when unread); other unread rows wear
    /// the unread dot's colour; read rows, nothing.
    private func rowWash(_ t: ThreadRow) -> Color? {
        let dark = colorScheme == .dark
        if t.pinned { return Color.pinnedWash(dark: dark, unread: t.unread) }
        return t.unread ? Color.unreadWash(dark: dark) : nil
    }

    private func swipes(_ saved: String, _ d: SwipeSide, _ t: ThreadRow) -> some View {
        SwipeButtons(
            side: SwipeSide(saved: saved, default: d), row: t,
            inSnoozed: model.mailbox == .snoozed && model.folder == nil,
            snooze: { snoozing = $0 }, move: { moving = $0 }, more: { more = $0 }
        )
    }

    /// Press and hold: the conversation's other actions (the More swipe
    /// shows the same in RowActionsSheet).
    @ViewBuilder
    private func rowMenu(_ t: ThreadRow) -> some View {
        Button { moving = t } label: { Label("Move or Label…", systemImage: "folder") }
        Button { Task { await model.setPinned(t, !t.pinned) } } label: { Label(t.pinned ? "Unpin" : "Pin", systemImage: t.pinned ? "pin.slash" : "pin") }
        Button { Task { await model.setStarred(t, !t.starred) } } label: { Label(t.starred ? "Unstar" : "Star", systemImage: t.starred ? "star.slash" : "star") }
        Button { Task { await model.setRead(t, t.unread) } } label: { Label(t.unread ? "Mark as Read" : "Mark as Unread", systemImage: t.unread ? "envelope.open" : "envelope.badge") }
    }

    /// Drafts (unified, or an account's Drafts folder) open in the composer.
    private var isDrafts: Bool {
        model.folder.map { $0.kind == .drafts } ?? (model.mailbox == .drafts)
    }

    @State private var debugOpen: ThreadRow?
    @State private var debugShown = false

    /// Debug builds only: `-show thread` opens the longest conversation and
    /// `-show snooze` the snooze sheet (`-show settings`, Settings; `-show add`, Add Account; `-show folders`, Folders; `-show compose`, a reply; `-show new`, a new message; `-show move`, the Move sheet; `-show html`, an HTML email) once the list loads, for screenshots
    /// from the simulator (where nothing can tap).
    private func debugShow() {
        #if DEBUG
        let args = ProcessInfo.processInfo.arguments
        guard !debugShown, let i = args.firstIndex(of: "-show"), i + 1 < args.count,
              let t = model.rows.max(by: { $0.count < $1.count }) else { return }
        debugShown = true
        switch args[i + 1] {
        case "thread": debugOpen = t
        case "snooze": snoozing = t
        case "settings": settingsOpen = true
        case "add": debugAdd = true
        case "folders": foldersOpen = true
        case "compose": Task { await model.startCompose(model.messages(t).last?.id ?? 0, .reply) }
        case "new": model.newMessage()
        case "move": moving = t
        case "html":
            Task {
                for r in model.rows where await model.messages(r).contains(where: { $0.hasHtml }) {
                    debugOpen = r
                    return
                }
            }
        default: break
        }
        #endif
    }
}

/// One conversation in the list: picture, people and date, subject with
/// badges, and a two-line preview, as on the desktop.
struct ThreadRowView: View {
    let row: ThreadRow
    let account: AccountInfo?
    let showAccount: Bool

    /// The preview; in a search, the words that matched in bold and in
    /// the full text colour, so you can see why it was found.
    private var snippet: AttributedString {
        guard !row.snippetParts.isEmpty else { return AttributedString(row.snippet) }
        var out = AttributedString()
        for part in row.snippetParts {
            var piece = AttributedString(part.text)
            if part.hit {
                piece.inlinePresentationIntent = .stronglyEmphasized
                piece.foregroundColor = .primary
            }
            out += piece
        }
        return out
    }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Avatar(name: row.people, email: row.latestEmail)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    if row.unread {
                        Circle().fill(Color.accentColor).frame(width: 8, height: 8)
                    }
                    Text(row.people)
                        .font(.subheadline.weight(row.unread ? .bold : .semibold))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    if let until = row.snoozedUntil {
                        Label(shortDate(until), systemImage: "clock")
                            .labelStyle(.titleAndIcon)
                            .font(.caption)
                            .foregroundStyle(.orange)
                    } else {
                        Text(shortDate(row.date))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    if showAccount, let account {
                        RoundedRectangle(cornerRadius: 1.5)
                            .fill(Color(hex: account.color))
                            .frame(width: 3, height: 13)
                    }
                }
                HStack(spacing: 4) {
                    Text(row.subject.isEmpty ? "(no subject)" : row.subject)
                        .font(.subheadline.weight(row.unread ? .semibold : .regular))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    if row.pinned { Image(systemName: "pin.fill").foregroundStyle(Color.pinnedTint) }
                    if row.hasAttachments { Image(systemName: "paperclip").foregroundStyle(.secondary) }
                    if row.starred { Image(systemName: "star.fill").foregroundStyle(.yellow) }
                    if row.count > 1 {
                        Text("\(row.count)")
                            .font(.caption2.weight(.medium))
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(.quaternary, in: RoundedRectangle(cornerRadius: 3))
                    }
                }
                .font(.caption)
                Text(snippet)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 4)
    }
}

/// "Pinned", with Hide or Show. Hidden, it says how many are tucked away.
struct PinnedHeader: View {
    let count: Int
    @Binding var hidden: Bool

    var body: some View {
        HStack {
            Label(hidden ? "Pinned (\(count))" : "Pinned", systemImage: "pin.fill")
                .labelStyle(.titleAndIcon)
            Spacer()
            Button(hidden ? "Show" : "Hide") {
                withAnimation { hidden.toggle() }
            }
            .font(.footnote.weight(.semibold))
            // In a List a button needs its own style to get its own taps,
            // and a bigger target than the word.
            .buttonStyle(.borderless)
            .padding(.vertical, 6)
            .padding(.leading, 16)
            .contentShape(Rectangle())
            .accessibilityLabel(hidden ? "Show pinned" : "Hide pinned")
        }
        // The whole heading toggles too.
        .contentShape(Rectangle())
        .onTapGesture { withAnimation { hidden.toggle() } }
    }
}

struct EmptyListView: View {
    let mailbox: Mailbox
    var inFolder = false
    var inTab = false
    let searching: Bool

    var body: some View {
        if searching {
            ContentUnavailableView.search
        } else if inTab {
            ContentUnavailableView("Nothing here right now", systemImage: "tray")
        } else if inFolder {
            ContentUnavailableView("No conversations here", systemImage: "folder")
        } else {
            switch mailbox {
            case .inbox:
                ContentUnavailableView("Inbox zero", systemImage: "leaf", description: Text("Nice work!"))
            case .snoozed:
                ContentUnavailableView("Nothing snoozed", systemImage: "clock", description: Text("Swipe left on a conversation to snooze it."))
            default:
                ContentUnavailableView("No conversations here", systemImage: "tray")
            }
        }
    }
}

extension Mailbox {
    /// The lists in the mailbox menu, in order.
    static let shown: [Mailbox] = [.inbox, .snoozed, .starred, .drafts, .sent, .archive, .trash]

    /// The list's name. With more than one account the Inbox gathers them
    /// all, so it's "Unified Inbox", as on the desktop.
    func title(unified: Bool) -> String {
        switch self {
        case .inbox: unified ? "Unified Inbox" : "Inbox"
        case .starred: "Starred"
        case .drafts: "Drafts"
        case .sent: "Sent"
        case .archive: "Archive"
        case .trash: "Trash"
        case .snoozed: "Snoozed"
        }
    }

    var icon: String {
        switch self {
        case .inbox: "tray"
        case .starred: "star"
        case .drafts: "doc"
        case .sent: "paperplane"
        case .archive: "archivebox"
        case .trash: "trash"
        case .snoozed: "clock"
        }
    }
}

extension ThreadRow: Identifiable {
    public var id: String { "\(accountId)/\(threadKey)" }
}
