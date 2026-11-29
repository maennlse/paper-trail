// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI
import UIKit
import OSLog

/// UICollectionView coordinates native context-menu lifts and drag/drop on the
/// same badge. Separate SwiftUI menu/drag recognizers compete for that gesture.
struct FolderBadgeList: UIViewRepresentable {
    let folders: [FolderInfo]
    let selected: String?
    let select: (String) -> Void
    let edit: (FolderInfo) -> Void
    let move: (String, Int) -> Void
    let reorder: (String, String, Bool) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    func makeUIView(context: Context) -> UICollectionView {
        let layout = UICollectionViewFlowLayout()
        layout.itemSize = CGSize(width: 48, height: 48)
        layout.minimumLineSpacing = 14
        layout.minimumInteritemSpacing = 0
        let view = UICollectionView(frame: .zero, collectionViewLayout: layout)
        view.accessibilityIdentifier = "folder-badges"
        view.backgroundColor = .clear
        view.contentInsetAdjustmentBehavior = .never
        // Keep this the rail's only scroll container so ancestor scroll
        // recognizers cannot compete with UIKit's native drag interaction.
        view.isScrollEnabled = true
        view.alwaysBounceVertical = false
        view.showsVerticalScrollIndicator = false
        view.dragInteractionEnabled = true
        view.allowsMultipleSelection = false
        view.register(UICollectionViewCell.self, forCellWithReuseIdentifier: "folder")
        view.dataSource = context.coordinator
        view.delegate = context.coordinator
        view.dragDelegate = context.coordinator
        view.dropDelegate = context.coordinator
        return view
    }

    func updateUIView(_ view: UICollectionView, context: Context) {
        context.coordinator.update(self, in: view)
    }

    final class Coordinator: NSObject, UICollectionViewDataSource,
                             UICollectionViewDelegate, UICollectionViewDragDelegate,
                             UICollectionViewDropDelegate {
        private struct DragReference {
            let owner: UUID
            let path: String
        }

        var parent: FolderBadgeList
        private var folders: [FolderInfo]
        private var selected: String?
        private var committingDrop = false
        private let owner = UUID()
        private let log = Logger(subsystem: "io.github.maennlse.paper-trail", category: "folder-drag")

        init(parent: FolderBadgeList) {
            self.parent = parent
            folders = parent.folders
            selected = parent.selected
        }

        func update(_ parent: FolderBadgeList, in view: UICollectionView) {
            self.parent = parent
            guard !committingDrop, !view.hasActiveDrag, !view.hasActiveDrop else { return }
            let previous = folders.map { [$0.path, $0.name, $0.color, $0.badge] }
            let current = parent.folders.map { [$0.path, $0.name, $0.color, $0.badge] }
            guard previous != current || selected != parent.selected else { return }
            folders = parent.folders
            selected = parent.selected
            view.reloadData()
        }

        func collectionView(_ collectionView: UICollectionView,
                            numberOfItemsInSection section: Int) -> Int { folders.count }

        func collectionView(_ collectionView: UICollectionView,
                            cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
            let folder = folders[indexPath.item]
            let cell = collectionView.dequeueReusableCell(withReuseIdentifier: "folder", for: indexPath)
            let color = Color(folderHex: folder.color)
            let isSelected = selected == folder.path
            cell.contentConfiguration = UIHostingConfiguration {
                FolderBadge(badge: folder.badge, color: color)
                    .background(isSelected ? color.opacity(0.15) : .clear,
                                in: RoundedRectangle(cornerRadius: 10))
                    .overlay(alignment: .leading) {
                        if isSelected {
                            Capsule().fill(color).frame(width: 3, height: 22)
                        }
                    }
            }.margins(.all, 0)
            cell.backgroundColor = .clear
            cell.isAccessibilityElement = true
            cell.accessibilityLabel = folder.name
            cell.accessibilityTraits = selected == folder.path ? [.button, .selected] : [.button]
            cell.accessibilityCustomActions = [
                UIAccessibilityCustomAction(name: "Edit Folder") { [weak self] _ in
                    self?.parent.edit(folder)
                    return self != nil
                },
                UIAccessibilityCustomAction(name: "Move Up") { [weak self] _ in
                    self?.parent.move(folder.path, -1)
                    return self != nil
                },
                UIAccessibilityCustomAction(name: "Move Down") { [weak self] _ in
                    self?.parent.move(folder.path, 1)
                    return self != nil
                }
            ]
            return cell
        }

        func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
            parent.select(folders[indexPath.item].path)
        }

        func collectionView(_ collectionView: UICollectionView,
                            contextMenuConfigurationForItemAt indexPath: IndexPath,
                            point: CGPoint) -> UIContextMenuConfiguration? {
            let folder = folders[indexPath.item]
            return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
                guard let self else { return nil }
                let edit = UIAction(title: "Edit Folder…", image: UIImage(systemName: "pencil")) { [weak self] _ in
                    self?.parent.edit(folder)
                }
                let up = UIAction(title: "Move Up", image: UIImage(systemName: "arrow.up"),
                                  attributes: indexPath.item == 0 ? .disabled : []) { [weak self] _ in
                    self?.parent.move(folder.path, -1)
                }
                let down = UIAction(title: "Move Down", image: UIImage(systemName: "arrow.down"),
                                    attributes: indexPath.item == self.folders.count - 1 ? .disabled : []) { [weak self] _ in
                    self?.parent.move(folder.path, 1)
                }
                return UIMenu(children: [edit, up, down])
            }
        }

        func collectionView(_ collectionView: UICollectionView,
                            itemsForBeginning session: UIDragSession,
                            at indexPath: IndexPath) -> [UIDragItem] {
            log.notice("Native folder drag items prepared")
            // Only an opaque token can be transferred. The source path stays
            // in the local drag session, scoped to this exact collection.
            let item = UIDragItem(itemProvider: NSItemProvider(object: UUID().uuidString as NSString))
            item.localObject = DragReference(owner: owner, path: folders[indexPath.item].path)
            return [item]
        }

        func collectionView(_ collectionView: UICollectionView,
                            dragSessionIsRestrictedToDraggingApplication session: UIDragSession) -> Bool { true }

        func collectionView(_ collectionView: UICollectionView, dragSessionWillBegin session: UIDragSession) {
            log.notice("Native folder drag session started")
        }

        func collectionView(_ collectionView: UICollectionView,
                            dragSessionAllowsMoveOperation session: UIDragSession) -> Bool { true }

        func collectionView(_ collectionView: UICollectionView, canHandle session: UIDropSession) -> Bool {
            guard session.localDragSession != nil, session.items.count == 1,
                  let reference = session.items.first?.localObject as? DragReference else { return false }
            return reference.owner == owner
        }

        func collectionView(_ collectionView: UICollectionView,
                            dropSessionDidUpdate session: UIDropSession,
                            withDestinationIndexPath destinationIndexPath: IndexPath?) -> UICollectionViewDropProposal {
            guard session.localDragSession != nil, session.items.count == 1,
                  let reference = session.items.first?.localObject as? DragReference,
                  reference.owner == owner else {
                return UICollectionViewDropProposal(operation: .forbidden)
            }
            return UICollectionViewDropProposal(operation: .move, intent: .insertAtDestinationIndexPath)
        }

        func collectionView(_ collectionView: UICollectionView,
                            performDropWith coordinator: UICollectionViewDropCoordinator) {
            guard coordinator.items.count == 1, let item = coordinator.items.first,
                  let reference = item.dragItem.localObject as? DragReference,
                  reference.owner == owner,
                  let source = folders.firstIndex(where: { $0.path == reference.path }),
                  !folders.isEmpty else { return }
            log.notice("Native folder drop accepted")
            let destination = min(coordinator.destinationIndexPath?.item ?? folders.count - 1, folders.count - 1)
            let target = folders[destination].path
            let after = source < destination
            let from = IndexPath(item: source, section: 0)
            let to = IndexPath(item: destination, section: 0)
            committingDrop = true
            collectionView.performBatchUpdates {
                let moved = self.folders.remove(at: source)
                self.folders.insert(moved, at: destination)
                collectionView.moveItem(at: from, to: to)
            } completion: { [weak self] _ in
                self?.committingDrop = false
                self?.parent.reorder(reference.path, target, after)
            }
            coordinator.drop(item.dragItem, toItemAt: to)
        }

        func collectionView(_ collectionView: UICollectionView, dragSessionDidEnd session: UIDragSession) {
            log.notice("Native folder drag ended")
            refreshAfterSession(collectionView)
        }

        func collectionView(_ collectionView: UICollectionView, dropSessionDidEnd session: UIDropSession) {
            refreshAfterSession(collectionView)
        }

        private func refreshAfterSession(_ view: UICollectionView) {
            DispatchQueue.main.async { [weak self, weak view] in
                guard let self, let view else { return }
                self.update(self.parent, in: view)
            }
        }
    }
}
