// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI
import UIKit

/// Native, scrollable folder badges with selection and context-menu actions.
struct FolderBadgeList: UIViewRepresentable {
    let folders: [FolderInfo]
    let selected: String?
    let select: (String) -> Void
    let edit: (FolderInfo) -> Void
    let move: (String, Int) -> Void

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
        view.isScrollEnabled = true
        view.alwaysBounceVertical = false
        view.showsVerticalScrollIndicator = false
        view.dragInteractionEnabled = false
        view.allowsMultipleSelection = false
        view.register(UICollectionViewCell.self, forCellWithReuseIdentifier: "folder")
        view.dataSource = context.coordinator
        view.delegate = context.coordinator
        return view
    }

    func updateUIView(_ view: UICollectionView, context: Context) {
        context.coordinator.update(self, in: view)
    }

    final class Coordinator: NSObject, UICollectionViewDataSource, UICollectionViewDelegate {
        var parent: FolderBadgeList
        private var folders: [FolderInfo]
        private var selected: String?

        init(parent: FolderBadgeList) {
            self.parent = parent
            folders = parent.folders
            selected = parent.selected
        }

        func update(_ parent: FolderBadgeList, in view: UICollectionView) {
            self.parent = parent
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
    }
}
